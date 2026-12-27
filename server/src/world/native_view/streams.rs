// DreamSeeker walks its whole object table after every type 7 or 8 message, so a view update
// may hold only one of each unless a section outgrows its count byte.
use super::*;

const SECTIONS: usize = 10;
/// DreamDaemon starts another message after this many records.
const MAX_RECORDS: u8 = 250;
const MAX_BYTES: usize = 32 * 1024;
const NOTHING: u32 = 0xffff;

#[derive(Clone, Copy)]
enum Section {
    Removed = 0,
    Position = 1,
    Next = 2,
    Dir = 3,
    Appearance = 4,
    PixelOffset = 5,
    StepOffset = 7,
    VisContents = 8,
    Particles = 9,
}

pub(super) const DEFAULT_STEP: ([i16; 2], u32) = ([0, 0], 32.0f32.to_bits());

/// What a client was last told about a movable. `on_map` is false for screen objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Placed {
    pub kind: u16,
    pub on_map: bool,
    pub position: [u16; 3],
    pub dir: u8,
    /// pixel_x, pixel_y, pixel_w and pixel_z. DreamSeeker ignores a movable's offsets in its appearance.
    pub offset: [i16; 4],
    /// step_x, step_y and step_size (f32 bits). Travels in section 7 separately from pixel offsets.
    pub step: ([i16; 2], u32),
    pub appearance: u32,
}

/// One type 7 (mobs) or type 8 (objects) message being filled.
pub(super) struct Stream {
    kind: u16,
    header: Option<Vec<u8>>,
    default_step_size: u32,
    counts: [u8; SECTIONS],
    bodies: [Vec<u8>; SECTIONS],
    links: std::collections::BTreeMap<u32, (u16, u32)>,
    done: Vec<Vec<u8>>,
}

impl Stream {
    pub(super) fn new(kind: u16, header: Option<Vec<u8>>) -> Self {
        Self {
            kind,
            header,
            default_step_size: DEFAULT_STEP.1,
            counts: [0; SECTIONS],
            bodies: Default::default(),
            links: Default::default(),
            done: Vec::new(),
        }
    }

    pub(super) fn with_default_step_size(mut self, step_size: u32) -> Self {
        self.default_step_size = step_size;
        self
    }

    /// What lies above `id` on its tile. Comes before the `place` of the same movable.
    pub(super) fn link(&mut self, id: u32, serial: u16, next: Option<u32>) {
        self.links.insert(id, (serial, next.unwrap_or(NOTHING)));
    }

    pub(super) fn remove(&mut self, id: u32, serial: u16) {
        self.reserve(0);
        self.record(Section::Removed, id, serial, &[]);
    }

    /// Sends only what differs from `old`, a movable new to the client gets every field.
    pub(super) fn place(&mut self, id: u32, serial: u16, old: Option<&Placed>, new: &Placed) {
        if old == Some(new) { return; }
        self.reserve(0);
        if old.is_none_or(|o| (o.on_map, o.position) != (new.on_map, new.position)) {
            let mut cell = [0xff; 6];
            if new.on_map {
                for (bytes, v) in cell.chunks_exact_mut(2).zip(new.position) {
                    bytes.copy_from_slice(&v.saturating_sub(1).to_le_bytes());
                }
            }
            self.record(Section::Position, id, serial, &cell);
            let next = self.links.remove(&id).map_or(NOTHING, |(_, next)| next);
            self.record(Section::Next, id, serial, &next.to_le_bytes());
        }
        if old.is_none_or(|o| o.dir != new.dir) {
            self.record(Section::Dir, id, serial, &[new.dir]);
        }
        if old.is_none_or(|o| o.appearance != new.appearance) {
            self.record(Section::Appearance, id, serial, &new.appearance.to_le_bytes());
        }
        if old.is_none_or(|o| o.offset != new.offset) {
            let mut bytes = [0u8; 8];
            for (chunk, v) in bytes.chunks_exact_mut(2).zip(new.offset) {
                chunk.copy_from_slice(&v.to_le_bytes());
            }
            self.record(Section::PixelOffset, id, serial, &bytes);
        }
        let default_step = ([0, 0], self.default_step_size);
        if match old {
            None => new.step != default_step,
            Some(o) => o.step != new.step,
        } {
            let mut bytes = [0u8; 8];
            bytes[0..2].copy_from_slice(&new.step.0[0].to_le_bytes());
            bytes[2..4].copy_from_slice(&new.step.0[1].to_le_bytes());
            bytes[4..8].copy_from_slice(&new.step.1.to_le_bytes());
            self.record(Section::StepOffset, id, serial, &bytes);
        }
    }

    pub(super) fn vis_contents(&mut self, id: u32, serial: u16, members: &[u8]) {
        self.reserve(members.len());
        self.record(Section::VisContents, id, serial, members);
    }

    pub(super) fn particles(&mut self, id: u32, serial: u16, definition: &[u8]) {
        self.reserve(definition.len());
        self.record(Section::Particles, id, serial, definition);
    }

    pub(super) fn finish(mut self, always: bool, frames: &mut Vec<(u16, Vec<u8>)>) {
        for (id, (serial, next)) in std::mem::take(&mut self.links) {
            self.reserve(0);
            self.record(Section::Next, id, serial, &next.to_le_bytes());
        }
        if always || self.header.is_some() || self.counts.iter().any(|&n| n != 0) { self.flush(false); }
        frames.extend(self.done.into_iter().map(|body| (self.kind, body)));
    }

    fn reserve(&mut self, extra: usize) {
        let size: usize = self.bodies.iter().map(Vec::len).sum();
        let filled = size != 0 && size + extra > MAX_BYTES;
        if filled || self.counts.contains(&MAX_RECORDS) { self.flush(true); }
    }

    /// `more` keeps the client from drawing a view it has only a part of.
    fn flush(&mut self, more: bool) {
        let mut body = self.header.take().unwrap_or_else(|| vec![1]);
        for (count, records) in self.counts.iter_mut().zip(&mut self.bodies) {
            body.push(std::mem::take(count));
            body.append(records);
        }
        body.push(u8::from(more));
        self.done.push(body);
    }

    fn record(&mut self, section: Section, id: u32, serial: u16, data: &[u8]) {
        let n = section as usize;
        self.counts[n] += 1;
        let body = &mut self.bodies[n];
        push_u32(body, id);
        push_u16(body, serial);
        body.extend_from_slice(data);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in super::super) type Records = [Vec<(u32, u16, Vec<u8>)>; SECTIONS];

    /// Splits a type 7 or 8 body into its header and the records of each section.
    pub(in super::super) fn decode(kind: u16, body: &[u8]) -> (Vec<u8>, Records) {
        let flags = body[0];
        let mut at = 1;
        if kind == T_OBJ_POSITION {
            at += 2 * (flags & 6).count_ones() as usize;
        } else {
            at += 4 * (flags & 6).count_ones() as usize;
            if flags & 6 != 0 {
                at += if body[at] == 0 { 6 } else { 1 } + 17 + 4;
            }
            at += 2 * (flags & 0x18).count_ones() as usize;
            at += usize::from(flags & 0x20 != 0);
            at += if flags & 0x40 != 0 { 9 } else { 0 };
            if flags & 0x80 != 0 {
                let mask = body[at];
                at += 1
                    + (mask & 3).count_ones() as usize
                    + if mask & 4 != 0 { 4 } else { 0 }
                    + if mask & 0x30 != 0 { 12 } else { 0 }
                    + if mask & 0x40 != 0 { 8 } else { 0 };
            }
        }
        let header = body[..at].to_vec();
        let records = std::array::from_fn(|section| {
            let count = body[at];
            at += 1;
            (0..count).map(|_| {
                let id = u32::from_le_bytes(body[at..at + 4].try_into().unwrap());
                let serial = u16::from_le_bytes(body[at + 4..at + 6].try_into().unwrap());
                at += 6;
                let word = |n: usize| usize::from(u16::from_le_bytes(body[at + n..at + n + 2].try_into().unwrap()));
                let len = match section {
                    0 => 0,
                    1 => 6,
                    2 | 4 => 4,
                    3 => 1,
                    5 | 7 => 8,
                    8 => 2 + 5 * word(0),
                    9 if word(0) == 0xffff => 4,
                    9 => particles::tests::definition_len(&body[at..]),
                    _ => panic!("unknown section {section}"),
                };
                at += len;
                (id, serial, body[at - len..at].to_vec())
            }).collect()
        });
        assert_eq!(at + 1, body.len(), "type {kind} body {body:02x?}");
        assert!(body[at] < 2);
        (header, records)
    }

    pub(in super::super) fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
    }

    fn at(kind: u16, x: u16, y: u16, dir: u8, appearance: u32) -> Placed {
        Placed { kind, on_map: true, position: [x, y, 1], dir, offset: [0; 4], step: DEFAULT_STEP, appearance }
    }

    fn sent(stream: Stream) -> Vec<Vec<u8>> {
        let mut frames = Vec::new();
        stream.finish(false, &mut frames);
        frames.into_iter().map(|f| f.1).collect()
    }

    // DreamDaemon 516.1689: two objects move, one of them turns, a third is new.
    #[test]
    fn one_tick_of_object_changes_matches_the_stock_message() {
        let mut objects = Stream::new(T_OBJ_POSITION, None);
        objects.remove(2, 4);
        objects.place(0, 2, Some(&at(8, 18, 20, 2, 5)), &at(8, 19, 20, 4, 8));
        objects.place(1, 3, Some(&at(8, 18, 21, 2, 5)), &at(8, 17, 21, 2, 5));
        objects.place(3, 6, None, &at(8, 21, 21, 2, 5));
        let stock = "01010200000004000300000000020012001300000001000000030010001400000003000000060014001400000003\
                     000000000200ffff0000010000000300ffff0000030000000600ffff00000200000000020004030000000600020200\
                     000000020008000000030000000600050000000103000000060000000000000000000000000000";
        assert_eq!(sent(objects), [bytes(stock)]);
    }

    // The player and an NPC step in the same tick: one message for the scroll and both mobs.
    #[test]
    fn a_step_puts_the_scroll_and_every_mob_in_one_message() {
        let header = bytes("0b15001500010306020000000000000000000000000042150013000c00");
        let mut mobs = Stream::new(T_MOB_POSITION, Some(header.clone()));
        mobs.place(0, 1, Some(&at(7, 21, 20, 4, 7)), &at(7, 22, 20, 4, 7));
        mobs.place(1, 5, Some(&at(7, 22, 21, 1, 9)), &at(7, 23, 21, 4, 10));
        let stock = bytes("0b15001500010306020000000000000000000000000042150013000c0000020000000001001500130000000100000005001600\
                           1400000002000000000100ffff0000010000000500ffff00000101000000050004010100000005000a000000000000000000");
        assert_eq!(sent(mobs), std::slice::from_ref(&stock));
        assert_eq!(decode(T_MOB_POSITION, &stock).0, header);
    }

    #[test]
    fn three_hundred_new_objects_split_at_the_stock_record_count() {
        let mut objects = Stream::new(T_OBJ_POSITION, None);
        for id in 0..300 { objects.place(id, 1, None, &at(8, 24, 20, 2, 5)); }
        let sent = sent(objects);
        assert_eq!(sent.iter().map(Vec::len).collect::<Vec<_>>(), [13262, 2662]);
        assert_eq!((sent[0][2], sent[1][2]), (250, 50));
        assert_eq!((sent[0].last(), sent[1].last()), (Some(&1), Some(&0)));
    }

    #[test]
    fn decode_handles_extended_sight_and_infrared() {
        let mut mobs = Stream::new(T_MOB_POSITION, Some(bytes("810400010100")));
        mobs.place(1, 2, None, &at(7, 5, 5, 2, 3));
        let raw = sent(mobs).pop().unwrap();
        let (header, records) = decode(T_MOB_POSITION, &raw);
        assert_eq!(header, bytes("810400010100"));
        assert_eq!(records[1].len(), 1);
    }

    #[test]
    fn pixel_offsets_travel_with_the_object() {
        let still = at(8, 7, 11, 2, 5);
        let mut objects = Stream::new(T_OBJ_POSITION, None);
        objects.place(2, 4, Some(&still), &Placed { offset: [17, 18, 0, 0], ..still });
        objects.place(7, 9, Some(&still), &Placed { offset: [19, 20, 0, 0], ..still });
        assert_eq!(sent(objects), [bytes("01000000000002020000000400110012000000000007000000090013001400000000000000000000")]);
    }

    #[test]
    fn step_offsets_travel_in_section_seven() {
        let still = at(8, 28, 19, 2, 12);
        let stepped = Placed { offset: [5, -3, 0, 0], step: ([7, 4], 32.0f32.to_bits()), ..still };
        let mut objects = Stream::new(T_OBJ_POSITION, None);
        objects.place(8, 10, None, &stepped);
        let raw = sent(objects).pop().unwrap();
        let (_, records) = decode(T_OBJ_POSITION, &raw);
        assert_eq!(records[5], [(8, 10, bytes("0500fdff00000000"))]);
        assert_eq!(records[7], [(8, 10, bytes("0700040000000042"))]);
    }

    #[test]
    fn nothing_changed_sends_nothing_unless_asked() {
        let mut mobs = Stream::new(T_MOB_POSITION, None);
        let same = at(7, 5, 5, 2, 3);
        mobs.place(1, 1, Some(&same), &same);
        assert!(sent(mobs).is_empty());
        let mut frames = Vec::new();
        Stream::new(T_MOB_POSITION, None).finish(true, &mut frames);
        assert_eq!(frames, [(T_MOB_POSITION, bytes("010000000000000000000000"))]);
    }
}
