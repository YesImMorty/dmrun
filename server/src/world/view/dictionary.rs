//! Each browser remembers a bounded set of appearance definitions. A changed
//! row can then carry its placement and a slot number, even after an object
//! has left and re-entered that browser's view.
//!
//! Slot indices and 128-bit content tags are pure deterministic functions of
//! serialized appearance JSON and are cached lazily on each immutable `WireRow`.
//! Encoding is therefore lock-free, order-independent, free of cross-client
//! slot thrashing, and byte-for-byte identical between single-threaded and
//! parallel view encoding.
use super::push_u32;
use super::rows::WireRow;
use std::hash::BuildHasher;

pub(super) const SLOTS: usize = 1024;
const MAX_ENTRY_BYTES: usize = 32 * 1024;
pub(super) const LAYER_SLOTS: usize = 2048;
pub(super) const WAYS: usize = 4;

pub(super) type Tag = [u64; 2];

/// Per-client 4-way set-associative LRU appearance / layer slot table.
///
/// Uses the exact wire-safe slot bounds (`0..1024` for appearances, `0..2048` for layers)
/// enforced by both web and native clients, grouping slots into 256 / 512 4-way sets
/// (`4 * 16 = 64 B` = one cache line per set). Evicting the minimum-epoch way within a set
/// automatically prefers empty slots, then least-recently-used slots from prior frames, and
/// only reuses a slot touched in the current frame if all 4 ways collided in the same frame.
#[derive(Clone, Default)]
pub(super) struct SlotTable {
    tags: Vec<Tag>,
    epochs: Vec<u32>,
    clock: u32,
}

impl SlotTable {
    #[inline]
    pub(super) fn ensure_len(&mut self, slots: usize) {
        if self.tags.is_empty() {
            debug_assert!(slots % WAYS == 0);
            self.tags.resize(slots, [0, 0]);
            self.epochs.resize(slots, 0);
            self.clock = 1;
        }
    }

    #[inline]
    pub(super) fn reset(&mut self) {
        self.tags.fill([0, 0]);
        self.epochs.fill(0);
        self.clock = 1;
    }

    #[inline]
    pub(super) fn begin_frame(&mut self) {
        if self.clock > 0xF000_0000 {
            for e in &mut self.epochs {
                if *e != 0 {
                    *e = 1;
                }
            }
            self.clock = 2;
        }
    }

    #[inline]
    pub(super) fn lookup(&mut self, st: SlotTag) -> Option<u16> {
        let base = usize::from(st.slot) & !(WAYS - 1);
        for way in 0..WAYS {
            let idx = base + way;
            if self.tags[idx] == st.tag {
                self.clock = self.clock.wrapping_add(1).max(2);
                self.epochs[idx] = self.clock;
                return Some(idx as u16);
            }
        }
        None
    }

    #[inline]
    pub(super) fn insert(&mut self, st: SlotTag) -> u16 {
        let base = usize::from(st.slot) & !(WAYS - 1);
        let mut victim = base;
        let mut best_epoch = self.epochs[base];
        if best_epoch != 0 {
            for way in 1..WAYS {
                let idx = base + way;
                let e = self.epochs[idx];
                if e < best_epoch {
                    best_epoch = e;
                    victim = idx;
                    if e == 0 {
                        break;
                    }
                }
            }
        }
        self.clock = self.clock.wrapping_add(1).max(2);
        self.tags[victim] = st.tag;
        self.epochs[victim] = self.clock;
        victim as u16
    }

    /// Look up `st` in its 4-way set; returns `(slot, true)` on hit or inserts into the LRU
    /// victim way and returns `(slot, false)` on miss.
    #[inline]
    pub(super) fn lookup_or_insert(&mut self, st: SlotTag) -> (u16, bool) {
        if let Some(hit) = self.lookup(st) {
            (hit, true)
        } else {
            (self.insert(st), false)
        }
    }

    #[cfg(test)]
    pub(super) fn is_all_empty(&self) -> bool {
        self.tags.iter().all(|&t| t == [0, 0])
    }
}

#[derive(Clone, Copy)]
pub(super) struct SlotTag {
    pub slot: u16,
    pub tag: Tag,
}

#[derive(Clone, Copy)]
pub(super) struct Layer {
    pub start: u16,
    pub end: u16,
    pub slot: u16,
    pub tag: Tag,
}

#[inline]
fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

#[inline]
fn scan_string_end(bytes: &[u8], quote_pos: usize) -> Option<usize> {
    let mut i = quote_pos + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn scan_value_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = skip_ws(bytes, start);
    let first = *bytes.get(i)?;
    match first {
        b'"' => scan_string_end(bytes, i),
        b'{' | b'[' => {
            let mut depth = 1usize;
            i += 1;
            while i < bytes.len() {
                match bytes[i] {
                    b'"' => i = scan_string_end(bytes, i)?,
                    b'{' | b'[' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' | b']' => {
                        depth -= 1;
                        i += 1;
                        if depth == 0 {
                            return Some(i);
                        }
                    }
                    _ => i += 1,
                }
            }
            None
        }
        _ => {
            while i < bytes.len() {
                match bytes[i] {
                    b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n' => break,
                    _ => i += 1,
                }
            }
            Some(i)
        }
    }
}

/// Zero-allocation scanner for top-level `"o"` and `"u"` layer arrays.
/// Produces exact byte spans in wire order, matching `serde_json::value::RawValue`.
fn scan_layers(body: &str, dict: &Dictionary) -> Box<[Layer]> {
    let bytes = body.as_bytes();
    let mut i = skip_ws(bytes, 0);
    if bytes.get(i) != Some(&b'{') {
        return Box::default();
    }
    i += 1;
    let mut spans = Vec::new();
    loop {
        i = skip_ws(bytes, i);
        match bytes.get(i) {
            Some(&b'}') | None => break,
            Some(&b',') => {
                i += 1;
                continue;
            }
            Some(&b'"') => {}
            _ => return Box::default(),
        }
        let key_start = i + 1;
        let Some(key_after) = scan_string_end(bytes, i) else {
            return Box::default();
        };
        let key = &bytes[key_start..key_after - 1];
        i = skip_ws(bytes, key_after);
        if bytes.get(i) != Some(&b':') {
            return Box::default();
        }
        i = skip_ws(bytes, i + 1);
        if matches!(key, b"o" | b"u") && bytes.get(i) == Some(&b'[') {
            i += 1;
            loop {
                i = skip_ws(bytes, i);
                match bytes.get(i) {
                    Some(&b']') => {
                        i += 1;
                        break;
                    }
                    Some(&b',') => {
                        i += 1;
                        continue;
                    }
                    None => return Box::default(),
                    _ => {}
                }
                let elem_start = i;
                let Some(elem_end) = scan_value_end(bytes, elem_start) else {
                    return Box::default();
                };
                if elem_end <= usize::from(u16::MAX) {
                    let child = &body[elem_start..elem_end];
                    if (24..=2048).contains(&child.len()) && child.starts_with('{') {
                        let st = dict.layer_slot_tag(child);
                        spans.push(Layer {
                            start: elem_start as u16,
                            end: elem_end as u16,
                            slot: st.slot,
                            tag: st.tag,
                        });
                    }
                }
                i = elem_end;
            }
        } else {
            let Some(val_end) = scan_value_end(bytes, i) else {
                return Box::default();
            };
            i = val_end;
        }
    }
    spans.into_boxed_slice()
}

pub(super) struct Dictionary {
    slot_hasher: foldhash::fast::FixedState,
    tag_a: foldhash::fast::FixedState,
    tag_b: foldhash::fast::FixedState,
}

impl Default for Dictionary {
    fn default() -> Self {
        Self {
            slot_hasher: foldhash::fast::FixedState::with_seed(0x9e37_79b9_7f4a_7c15),
            tag_a: foldhash::fast::FixedState::with_seed(0x517c_c1b7_2722_0a95),
            tag_b: foldhash::fast::FixedState::with_seed(0xd6e8_feb8_6659_fd93),
        }
    }
}

impl Dictionary {
    #[inline]
    pub(super) fn tag(&self, body: &str) -> Tag {
        let len_mix = (body.len() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        // Low bit forced to 1 so [0, 0] is strictly reserved for empty/reset slots.
        let a = self.tag_a.hash_one(body) | 1;
        let b = self.tag_b.hash_one(body) ^ len_mix;
        [a, b]
    }

    #[inline]
    pub(super) fn slot_tag(&self, body: &str) -> SlotTag {
        SlotTag {
            slot: (self.slot_hasher.hash_one(body) as usize % SLOTS) as u16,
            tag: self.tag(body),
        }
    }

    #[inline]
    pub(super) fn layer_slot_tag(&self, child: &str) -> SlotTag {
        SlotTag {
            slot: (self.slot_hasher.hash_one(child) as usize % LAYER_SLOTS) as u16,
            tag: self.tag(child),
        }
    }

    /// Deterministic, zero-allocation slot + 128-bit tag computed directly from a parsed
    /// `BinaryApp` without allocating a JSON DOM or string buffer.
    /// Returns `None` when the approximate serialized layer size falls outside `24..=2048`.
    #[inline]
    pub(super) fn binary_layer_slot_tag(
        &self,
        app: &dmrun_protocol::binary_view::BinaryApp,
    ) -> Option<SlotTag> {
        use std::hash::Hasher;
        let approx_len = app.approx_json_len();
        if !(24..=2048).contains(&approx_len) {
            return None;
        }
        let mut hs = self.slot_hasher.build_hasher();
        let mut ha = self.tag_a.build_hasher();
        let mut hb = self.tag_b.build_hasher();
        app.hash_canonical(&mut hs);
        app.hash_canonical(&mut ha);
        app.hash_canonical(&mut hb);
        let len_mix = (approx_len as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        // Pin the preferred home slot to way 0 of its 4-way set (`slot & !3`).
        let home_slot = ((hs.finish() as usize % LAYER_SLOTS) & !(WAYS - 1)) as u16;
        Some(SlotTag {
            slot: home_slot,
            tag: [ha.finish() | 1, hb.finish() ^ len_mix],
        })
    }

    pub fn write(
        &self,
        out: &mut String,
        row: &WireRow,
        known: &mut SlotTable,
        known_layers: Option<&mut SlotTable>,
    ) {
        let appearance = &row.json[row.appearance.clone()];
        if !(8..=MAX_ENTRY_BYTES).contains(&appearance.len()) {
            out.push_str(&row.json);
            return;
        }
        known.ensure_len(SLOTS);
        let st = *row.slot_tag.get_or_init(|| self.slot_tag(appearance));
        out.push_str(&row.json[..row.appearance.start]);
        let (slot, hit) = known.lookup_or_insert(st);
        if hit {
            push_u32(out, u32::from(slot));
        } else {
            out.push('[');
            push_u32(out, u32::from(slot));
            out.push(',');
            let mut end = 0;
            if let Some(known_l) = known_layers.filter(|_| appearance.len() >= 256) {
                let spans = row.layers.get_or_init(|| scan_layers(appearance, self));
                if !spans.is_empty() {
                    known_l.ensure_len(LAYER_SLOTS);
                }
                for layer in spans.iter() {
                    let (start, next) = (usize::from(layer.start), usize::from(layer.end));
                    out.push_str(&appearance[end..start]);
                    let (lslot, lhit) = known_l.lookup_or_insert(SlotTag { slot: layer.slot, tag: layer.tag });
                    if lhit {
                        push_u32(out, u32::from(lslot));
                    } else {
                        out.push('[');
                        push_u32(out, u32::from(lslot));
                        out.push(',');
                        out.push_str(&appearance[start..next]);
                        out.push(']');
                    }
                    end = next;
                }
            }
            out.push_str(&appearance[end..]);
            // Carry the resolution order: a later layer slot can overwrite an
            // earlier one in this definition, including across o/u.
            if end != 0 {
                out.push_str(",1");
            }
            out.push(']');
        }
        out.push_str(&row.json[row.appearance.end..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::ObjId;
    use std::rc::Rc;

    #[test]
    fn repeated_layers_preserve_escaped_text_and_definition_order() {
        let coat = serde_json::json!({"i":"cloth/coat.dmi","mt":"nested \"o\":[ brackets [{ and 汉字"});
        let body = format!(r#"{{"u":[{coat},{coat}],"s":"{}","o":[{coat}]}}"#, "x".repeat(150));
        let mut row = super::super::rows::test_row(ObjId(1), format!("[1,{body}]"));
        Rc::get_mut(&mut row).unwrap().wire.appearance = 3..3 + body.len();
        let table = Dictionary::default();
        let mut known = SlotTable::default();
        let mut known_layers = SlotTable::default();
        let mut wire = String::new();
        table.write(&mut wire, &row.wire, &mut known, Some(&mut known_layers));
        let decoded: serde_json::Value = serde_json::from_str(&wire).unwrap();
        let app = &decoded[1][1];
        let slot = app["u"][0][0].as_u64().unwrap();
        assert_eq!(app["u"][0][1], coat);
        assert_eq!(app["u"][1], slot);
        assert_eq!(app["o"][0], slot);
        assert_eq!(decoded[1][2], 1);
        wire.clear();
        known.reset();
        table.write(&mut wire, &row.wire, &mut known, None);
        let legacy: serde_json::Value = serde_json::from_str(&wire).unwrap();
        assert_eq!(legacy[1][1]["o"][0], coat);
        assert_eq!(legacy[1].as_array().unwrap().len(), 2);
    }

    #[test]
    fn definitions_survive_collisions_and_independent_client_resync() {
        let table = Dictionary::default();
        let row = |body: &str| -> super::super::rows::Handle {
            let mut row = super::super::rows::test_row(ObjId(1), format!("[1,{body}]"));
            let r = Rc::get_mut(&mut row).unwrap();
            r.wire.appearance = 3..3 + body.len();
            // Force all appearances into the same 4-way set (set 4 -> slots 16..20).
            let _ = r.wire.slot_tag.set(SlotTag { slot: 17, tag: table.tag(body) });
            row
        };
        let a = row(r#"{"layer":2}"#);
        let b = row(r#"{"layer":3}"#);
        let c = row(r#"{"layer":4}"#);
        let d = row(r#"{"layer":5}"#);
        let e = row(r#"{"layer":6}"#);
        let mut alice = SlotTable::default();
        let mut bob = SlotTable::default();
        let encode = |r: &super::super::rows::Handle, known: &mut SlotTable| {
            let mut text = String::new();
            table.write(&mut text, &r.wire, known, None);
            text
        };
        // 4 colliding items fill the 4 ways (16, 17, 18, 19) with zero evictions!
        assert_eq!(encode(&a, &mut alice), r#"[1,[16,{"layer":2}]]"#);
        assert_eq!(encode(&a, &mut alice), "[1,16]");
        assert_eq!(encode(&a, &mut bob), r#"[1,[16,{"layer":2}]]"#);
        assert_eq!(encode(&b, &mut bob), r#"[1,[17,{"layer":3}]]"#);
        assert_eq!(encode(&c, &mut bob), r#"[1,[18,{"layer":4}]]"#);
        assert_eq!(encode(&d, &mut bob), r#"[1,[19,{"layer":5}]]"#);
        // All 4 ways hit on Bob without thrashing.
        assert_eq!(encode(&a, &mut bob), "[1,16]");
        assert_eq!(encode(&b, &mut bob), "[1,17]");
        // Independent per-client tables: Bob's inserts never touch Alice.
        assert_eq!(encode(&a, &mut alice), "[1,16]");
        assert_eq!(encode(&b, &mut alice), r#"[1,[17,{"layer":3}]]"#);
        // 5th colliding item on Bob evicts the LRU way (`c` in slot 18, since `a` and `b` were touched after `c`).
        assert_eq!(encode(&e, &mut bob), r#"[1,[18,{"layer":6}]]"#);
        assert_eq!(encode(&a, &mut bob), "[1,16]");
        assert_eq!(encode(&b, &mut bob), "[1,17]");
        assert_eq!(encode(&d, &mut bob), "[1,19]");
        assert_eq!(encode(&e, &mut bob), "[1,18]");
        bob.reset();
        assert_eq!(encode(&a, &mut bob), r#"[1,[16,{"layer":2}]]"#);
    }
}
