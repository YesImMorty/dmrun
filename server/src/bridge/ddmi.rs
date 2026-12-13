//! Bounded DDMI replay for source selections and pixel operations observed on
//! DreamDaemon 516.1689. Unknown recipes are omitted as a whole.
use crate::icons::{self, Blend, ColorMatrix, Icon, Sprite, RGBA};
use anyhow::{ensure, Context, Result};
use std::rc::Rc;

use super::resources::MAX_DIMENSION;

pub(super) const MAX_RECIPE_BYTES: usize = 64 << 10;
const MAX_ATLAS_PIXELS: usize = 4 << 20;
const MAX_CELL_PIXELS: usize = 256 << 10;
const MAX_WORK_PIXELS: usize = 4 << 20;
const ALL: u8 = 0xff;

// Compact direction indices follow the DMI cell order.
const DIRECTIONS: [i32; 8] = [2, 1, 4, 8, 6, 10, 5, 9];

pub(super) struct IconRecipe<'a> {
    operations: Vec<Operation<'a>>,
}

enum Operation<'a> {
    Source(u32),
    Blank,
    Select(Option<&'a str>, Selection),
    Insert(Option<&'a str>, Selection, f32),
    Blend(Blend, i32, i32),
    Intensity([f32; 3]),
    Matrix(ColorMatrix),
    Swap(RGBA, RGBA, bool),
    DrawBox(RGBA, [i32; 4]),
    ColorBlend(RGBA, Blend),
    Flip(i32),
    Turn(f32),
    Shift(i32, i32, bool),
    Scale(u32, u32),
    Crop([i32; 4]),
}

fn take<'a, const N: usize>(bytes: &mut &'a [u8]) -> Option<&'a [u8; N]> {
    let (head, rest) = bytes.split_first_chunk()?;
    *bytes = rest;
    Some(head)
}

fn dimensions(w: u32, h: u32) -> bool {
    let (w, h) = (w as usize, h as usize);
    (1..=MAX_DIMENSION).contains(&w) && (1..=MAX_DIMENSION).contains(&h) && w * h <= MAX_CELL_PIXELS
}

fn consume(budget: &mut usize, pixels: usize) -> Option<()> {
    *budget = budget.checked_sub(pixels)?;
    Some(())
}

#[derive(Clone, Copy)]
struct Selection {
    dir: Option<usize>,
    frame: Option<usize>,
    moving: Option<bool>,
}

impl Selection {
    fn parse(program: &mut &[u8]) -> Option<Self> {
        let &[dir, frame, movement] = take(program)?;
        if dir != ALL && dir >= 8 {
            return None;
        }
        Some(Self {
            dir: (dir != ALL).then_some(dir as usize),
            frame: icons::wire_frame(frame),
            moving: match movement {
                ALL => None,
                0 => Some(false),
                1 => Some(true),
                _ => return None,
            },
        })
    }
}

fn float(program: &mut &[u8]) -> Option<f32> {
    let value = f32::from_le_bytes(*take(program)?);
    value.is_finite().then_some(value)
}

fn blend_mode(program: &mut &[u8]) -> Option<Blend> {
    Some(match take::<1>(program)?[0] {
        0 | 3 => Blend::Add,
        1 => Blend::Subtract,
        2 => Blend::Or,
        4 => Blend::Multiply,
        7 => Blend::Overlay,
        8 => Blend::Underlay,
        _ => return None,
    })
}

fn color(program: &mut &[u8]) -> Option<RGBA> {
    let &[r, g, b, a] = take(program)?;
    Some(RGBA::new(r, g, b, a))
}

impl<'a> Operation<'a> {
    fn parse(program: &mut &'a [u8]) -> Option<Self> {
        let i16s = |data: &[u8; 8]| {
            std::array::from_fn(|i| i32::from(i16::from_le_bytes([data[i * 2], data[i * 2 + 1]])))
        };
        let direction = |index: u8| DIRECTIONS.get(index as usize).copied();
        let opcode = take::<1>(program)?[0];
        Some(match opcode {
            1 => {
                let slot = u32::from_le_bytes(*take(program)?);
                match take::<1>(program)?[0] {
                    8 => Self::Source(slot),
                    1 if slot == 0xffff => Self::Blank,
                    _ => return None,
                }
            }
            4 | 5 => {
                let name = if opcode == 5 {
                    let end = program.iter().position(|&b| b == 0)?;
                    let text = std::str::from_utf8(&program[..end]).ok()?;
                    // Stock writes literal line breaks inside the quoted DMI
                    // state name. The shared reader (server/lang/src/dmi.rs)
                    // and the bridge's frame-limit scan in validate_dmi need
                    // to honor quoted values across lines before replay can
                    // preserve the name for chained recipes and /meta.
                    if text.contains(['\r', '\n']) {
                        return None;
                    }
                    *program = &program[end + 1..];
                    Some(text)
                } else {
                    if *take::<4>(program)? != [0; 4] {
                        return None;
                    }
                    None
                };
                let op = take::<1>(program)?[0];
                let selection = Selection::parse(program)?;
                match op {
                    0x40 => Self::Select(name, selection),
                    0x41 => {
                        Self::Insert(name, selection, i32::from_le_bytes(*take(program)?) as f32)
                    }
                    0x4e => Self::Insert(name, selection, float(program)?),
                    _ => return None,
                }
            }
            3 => {
                let first = color(program)?;
                match take::<1>(program)?[0] {
                    0x49 => Self::DrawBox(first, i16s(take(program)?)),
                    0x42 => Self::ColorBlend(first, blend_mode(program)?),
                    3 => {
                        let to = color(program)?;
                        let &[0x48, alpha @ 0..=1] = take(program)? else {
                            return None;
                        };
                        Self::Swap(first, to, alpha != 0)
                    }
                    _ => return None,
                }
            }
            0x42 | 0x4d => {
                let mode = blend_mode(program)?;
                let [x, y] = if opcode == 0x4d {
                    [
                        i16::from_le_bytes(*take(program)?),
                        i16::from_le_bytes(*take(program)?),
                    ]
                } else {
                    [1, 1]
                };
                Self::Blend(mode, i32::from(x), i32::from(y))
            }
            0x43 => Self::Intensity([float(program)?, float(program)?, float(program)?]),
            0x44 => Self::Flip(direction(take::<1>(program)?[0])?),
            0x45 => Self::Turn(float(program)?),
            0x47 => {
                let &[index, low, high, wrap @ 0..=1] = take(program)? else {
                    return None;
                };
                Self::Shift(
                    direction(index)?,
                    i32::from(i16::from_le_bytes([low, high])),
                    wrap != 0,
                )
            }
            0x4a => {
                let channels = match take::<1>(program)?[0] {
                    12 => 3,
                    20 => 4,
                    _ => return None,
                };
                let mut matrix = [[0.0; 4]; 5];
                matrix[3][3] = 1.0;
                for row in (0..channels).chain([4]) {
                    for coefficient in &mut matrix[row][..channels] {
                        *coefficient = float(program)?;
                    }
                }
                Self::Matrix(matrix)
            }
            0x4b => Self::Scale(
                u16::from_le_bytes(*take(program)?) as u32,
                u16::from_le_bytes(*take(program)?) as u32,
            ),
            0x4c => Self::Crop(i16s(take(program)?)),
            _ => return None,
        })
    }

    fn apply(&self, sprite: &mut Sprite, budget: &mut usize) -> Option<()> {
        let w = sprite.w as i32;
        let h = sprite.h as i32;
        let images = sprite.images.len();
        let pixels = sprite.w as usize * sprite.h as usize * images;
        match *self {
            Self::Matrix(ref matrix) => {
                consume(budget, pixels)?;
                sprite.map_pixels(|p| icons::apply_matrix(p, matrix));
            }
            Self::Swap(from, to, alpha) => {
                consume(budget, pixels)?;
                sprite.map_pixels(|p| icons::swap_color(p, from, to, alpha));
            }
            Self::Intensity(factors) => {
                consume(budget, pixels)?;
                sprite.set_intensity(factors);
            }
            Self::Source(_)
            | Self::Blank
            | Self::Select(..)
            | Self::Insert(..)
            | Self::Blend(..) => unreachable!(),
            Self::DrawBox(color, [x1, y1, x2, y2]) => {
                let (left, right) = (x1.min(x2).max(1), x1.max(x2).min(w));
                let (bottom, top) = (y1.min(y2).max(1), y1.max(y2).min(h));
                if left > right || bottom > top {
                    return Some(());
                }
                let cost = (right - left + 1) as usize * (top - bottom + 1) as usize * images;
                consume(budget, cost)?;
                for frame in &mut sprite.images {
                    let frame = Rc::make_mut(frame);
                    for y in bottom..=top {
                        let row = (h - y) as usize * w as usize;
                        frame[row + left as usize - 1..row + right as usize].fill(color);
                    }
                }
            }
            Self::ColorBlend(color, mode) => {
                consume(budget, pixels)?;
                sprite.map_pixels(|pixel| icons::blend_color(pixel, color, mode));
            }
            Self::Flip(dir) => {
                consume(budget, pixels)?;
                sprite.flip(dir);
            }
            Self::Turn(angle) => {
                consume(budget, pixels)?;
                sprite.turn(angle);
            }
            Self::Shift(dir, offset, wrap) => {
                consume(budget, pixels)?;
                sprite.shift(dir, offset, wrap);
            }
            Self::Scale(width, height) => {
                if !dimensions(width, height) {
                    return None;
                }
                // A mixed grow/shrink can visit source samples along the
                // shrinking axis for every output pixel on the growing axis.
                let work = (sprite.w.max(width) as usize * sprite.h.max(height) as usize)
                    .checked_mul(images)?;
                consume(budget, work)?;
                sprite.scale(width, height);
            }
            Self::Crop([left, top, right, bottom]) => {
                let width = u32::try_from(right - left).ok()?;
                let height = u32::try_from(bottom - top).ok()?;
                if !dimensions(width, height) {
                    return None;
                }
                consume(
                    budget,
                    (width as usize * height as usize).checked_mul(images)?,
                )?;
                // Wire rectangles are top-left, zero-based, and half-open.
                sprite.crop(left + 1, h - bottom + 1, right, h - top);
            }
        }
        Some(())
    }
}

impl<'a> IconRecipe<'a> {
    pub(super) fn parse(record: &'a [u8]) -> Result<Option<Self>> {
        ensure!(
            record.len() >= 8 && record.starts_with(b"DDMI"),
            "invalid DDMI header"
        );
        let len = u32::from_le_bytes(record[4..8].try_into().unwrap()) as usize;
        ensure!(len == record.len() - 8, "invalid DDMI length");
        if len > MAX_RECIPE_BYTES {
            return Ok(None);
        }
        Ok(Self::program(&record[8..]))
    }

    fn program(mut program: &'a [u8]) -> Option<Self> {
        let mut operations = Vec::new();
        let mut depth = 0;
        while !program.is_empty() {
            let op = Operation::parse(&mut program)?;
            match op {
                Operation::Source(_) | Operation::Blank => {
                    depth += 1;
                    if depth > 32 {
                        return None;
                    }
                }
                Operation::Blend(..) | Operation::Insert(..) if depth >= 2 => depth -= 1,
                Operation::Blend(..) | Operation::Insert(..) => return None,
                _ if depth == 0 => return None,
                _ => (),
            }
            operations.push(op);
        }
        (depth == 1).then_some(Self { operations })
    }

    pub(super) fn sources(&self) -> impl Iterator<Item = u32> + '_ {
        self.operations.iter().filter_map(|op| match op {
            Operation::Source(slot) => Some(*slot),
            _ => None,
        })
    }

    /// Only validated local DMI resources can be supplied by the resolver.
    /// Charge before decoding, growing, or copying a frame, across the entire
    /// operand stack. Check padding in the final rectangular atlas separately.
    pub(super) fn replay_with<'s>(
        &self,
        blank_size: (u32, u32),
        mut source: impl FnMut(u32) -> Result<(Vec<u8>, Option<&'s [(usize, f32)]>)>,
    ) -> Result<Option<Icon>> {
        let mut stack = Vec::new();
        let mut budget = MAX_WORK_PIXELS;
        for op in &self.operations {
            match *op {
                Operation::Blank => {
                    let (w, h) = blank_size;
                    if !dimensions(w, h) {
                        return Ok(None);
                    }
                    stack.push(Icon { w, h, states: Vec::new() });
                }
                Operation::Source(slot) => {
                    let (bytes, generated_delays) = source(slot)?;
                    let (w, h) = lodepng::Decoder::new().inspect(&bytes)?;
                    let pixels = w.saturating_mul(h);
                    if pixels > MAX_ATLAS_PIXELS || consume(&mut budget, pixels).is_none() {
                        return Ok(None);
                    }
                    let (atlas, meta) = dm::dmi::Metadata::from_bytes(&bytes)?;
                    if !dimensions(meta.width, meta.height) {
                        return Ok(None);
                    }
                    let (width, height) = (meta.width, meta.height);
                    let empty = meta.states.is_empty() && generated_delays.is_some();
                    let mut icon = if empty {
                        Icon {
                            w: width,
                            h: height,
                            states: Vec::new(),
                        }
                    } else {
                        icons::decode_icon(atlas, meta)
                    };
                    for &(state, delay) in generated_delays.unwrap_or_default() {
                        let sprite = &mut icon
                            .states
                            .get_mut(state)
                            .context("missing generated delay state")?
                            .1;
                        sprite.delays = vec![delay];
                    }
                    stack.push(icon);
                }
                Operation::Select(name, sel) => {
                    let icon = stack.last_mut().unwrap();
                    if consume(&mut budget, cells(icon)).is_none() {
                        return Ok(None);
                    }
                    *icon = icon.select(name, sel.dir, sel.frame, sel.moving);
                }
                Operation::Blend(mode, x, y) => {
                    let other = stack.pop().unwrap();
                    let icon = stack.last_mut().unwrap();
                    for (name, sprite) in &icon.states {
                        if consume(&mut budget, other.states.len()).is_none() {
                            return Ok(None);
                        }
                        if let Some(b) = Icon::blend_source(&other, name, sprite.movement) {
                            let work = (sprite.dirs.max(b.dirs) * sprite.frames.max(b.frames))
                                .saturating_mul(sprite.w as usize * sprite.h as usize);
                            if consume(&mut budget, work).is_none() {
                                return Ok(None);
                            }
                        }
                    }
                    icon.blend_icon(&other, mode, x, y);
                }
                Operation::Insert(name, sel, delay) => {
                    let other = stack.pop().unwrap();
                    let icon = stack.last_mut().unwrap();
                    let name = name.unwrap_or("");
                    let moving = sel.moving.unwrap_or(false);
                    let Some((_, src)) = other.states.first() else {
                        continue;
                    };
                    if (icon.w, icon.h) != (other.w, other.h) {
                        let work = (icon.w.max(other.w) as usize * icon.h.max(other.h) as usize)
                            .saturating_mul(cells(icon));
                        if consume(&mut budget, work).is_none() {
                            return Ok(None);
                        }
                    }
                    let prev = icon
                        .states
                        .iter()
                        .find(|(n, s)| n == name && s.movement == moving);
                    let (dirs, frames) = prev.map_or((1, 1), |(_, s)| (s.dirs, s.frames));
                    let new_dirs = sel.dir.map_or(src.dirs, |d| {
                        if d == 0 {
                            1
                        } else if d < 4 {
                            4
                        } else {
                            8
                        }
                    });
                    let work = (dirs.max(new_dirs)
                        * frames.max(sel.frame.map_or(src.frames, |f| f + 1)))
                    .saturating_mul(other.w as usize * other.h as usize);
                    if consume(&mut budget, work.saturating_add(icon.states.len())).is_none() {
                        return Ok(None);
                    }
                    icon.insert(&other, name, sel.dir, sel.frame, moving, delay);
                }
                _ => {
                    let icon = stack.last_mut().unwrap();
                    for (_, sprite) in &mut icon.states {
                        if consume(&mut budget, 1).is_none()
                            || op.apply(sprite, &mut budget).is_none()
                        {
                            return Ok(None);
                        }
                    }
                    if icon.states.is_empty() {
                        let size = match *op {
                            Operation::Scale(w, h) => Some((w, h)),
                            Operation::Crop([left, top, right, bottom]) => {
                                Some(((right - left) as u32, (bottom - top) as u32))
                            }
                            _ => None,
                        };
                        if let Some((w, h)) = size {
                            if !dimensions(w, h) {
                                return Ok(None);
                            }
                            (icon.w, icon.h) = (w, h);
                        }
                    } else {
                        icon.sync_size();
                    }
                }
            }
        }
        let icon = stack.pop().unwrap();
        let count = cells(&icon).max(1);
        let columns = (count as f64).sqrt().ceil() as usize;
        let width = columns * icon.w as usize;
        let height = count.div_ceil(columns) * icon.h as usize;
        if width > MAX_DIMENSION
            || height > MAX_DIMENSION
            || width.saturating_mul(height) > MAX_ATLAS_PIXELS
        {
            return Ok(None);
        }
        Ok(Some(icon))
    }

    #[cfg(test)]
    fn replay(&self, source: &[u8]) -> Result<Option<Icon>> {
        self.replay_with((32, 32), |_| Ok((source.to_vec(), None)))
    }
}

fn cells(icon: &Icon) -> usize {
    icon.states.iter().map(|(_, s)| s.images.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::collections::BTreeMap;
    use std::path::Path;

    #[test]
    fn state_names_keep_wire_characters_and_reject_literal_line_breaks() {
        let parse_name = |name: &[u8]| {
            let op = [b"\x05".as_slice(), name, b"\0\x40\xff\xff\xff"].concat();
            match Operation::parse(&mut op.as_slice()) {
                Some(Operation::Select(Some(text), _)) => Some(text.to_owned()),
                _ => None,
            }
        };
        assert_eq!(parse_name(br#"a"b\c"#).as_deref(), Some(r#"a"b\c"#));
        assert_eq!(parse_name(b"a\nb"), None);
        assert_eq!(parse_name(b"a\r\nb"), None);
    }

    #[derive(Deserialize)]
    struct Case {
        archive: Vec<String>,
        ddmi: String,
        reference: String,
    }

    fn samples() -> BTreeMap<String, Case> {
        serde_json::from_str(include_str!(
            "../../../tests/native/dynamic-icon/ddmi/stock/cases.json"
        ))
        .unwrap()
    }

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn icon_programs_match_stock_fcopy_rgba_and_dmi_cells() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/native/dynamic-icon/ddmi");
        let cases = samples();
        assert_eq!(cases["partial"].ddmi, cases["alternate"].ddmi);
        assert_ne!(cases["partial"].reference, cases["alternate"].reference);
        assert_eq!(cases["partial"].reference, cases["padded"].reference);
        assert_ne!(cases["partial"].ddmi, cases["padded"].ddmi);
        for (name, case) in cases {
            let data = bytes(&case.ddmi);
            let recipe = IconRecipe::parse(&data).unwrap().unwrap();
            let path = match case.archive[recipe.sources().next().unwrap() as usize].as_str() {
                "equipment.dmi" => dir.join("../../equipment.dmi"),
                name @ ("alternate.dmi" | "moving.dmi") => dir.join("stock").join(name),
                name @ ("facings_cardinal.dmi" | "facings_square.dmi") => {
                    dir.join("../../../diff/icons").join(name)
                }
                other => panic!("unexpected source {other}"),
            };
            let source = std::fs::read(path).unwrap();
            let icon = recipe
                .replay(&source)
                .unwrap()
                .unwrap_or_else(|| panic!("omitted {name}"));
            let reference = std::fs::read(dir.join("stock").join(case.reference)).unwrap();
            let (expected, metadata) = dm::dmi::Metadata::from_bytes(&reference).unwrap();
            assert_eq!(
                (icon.w, icon.h),
                (metadata.width, metadata.height),
                "{name}"
            );
            let state = icon.state("").unwrap();
            let expected_state = metadata.get_icon_state(&"".into()).unwrap();
            assert!(!expected_state.movement, "{name}");
            assert_eq!(
                (state.dirs, state.frames),
                (expected_state.dirs.count(), expected_state.frames.count()),
                "{name}"
            );
            if state.frames > 1 {
                let expected_delays: Vec<_> = (0..state.frames)
                    .map(|i| expected_state.frames.delay(i))
                    .collect();
                assert_eq!(state.delays, expected_delays, "{name}");
            }
            let (w, h) = (state.w as usize, state.h as usize);
            let cols = expected.width / w;
            for (i, cell) in state.images.iter().enumerate() {
                let index = expected_state.offset + i;
                let x = (index % cols) * w;
                let y = (index / cols) * h;
                for (row, actual) in cell.chunks_exact(w).enumerate() {
                    let start = (y + row) * expected.width + x;
                    if let Some(x) = actual
                        .iter()
                        .zip(&expected.buffer[start..start + w])
                        .position(|(a, b)| a != b)
                    {
                        panic!(
                            "{name} cell {i}, pixel ({x}, {row}): expected {:?}, got {:?}",
                            expected.buffer[start + x],
                            actual[x]
                        );
                    }
                }
            }
        }
    }

    #[derive(Deserialize)]
    struct MultiCase {
        archive: Vec<String>,
        programs: Vec<String>,
        reference: String,
    }

    #[test]
    fn extended_stock_recipes_match_all_states_and_pixels_after_encoding() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/native/dynamic-icon/ddmi/extended");
        let cases: BTreeMap<String, MultiCase> = serde_json::from_str(include_str!(
            "../../../tests/native/dynamic-icon/ddmi/extended/cases.json"
        ))
        .unwrap();
        let mut errors = Vec::new();
        for (name, case) in cases {
            let mut slots: Vec<_> = case
                .archive
                .iter()
                .map(|file| (std::fs::read(dir.join(file)).unwrap(), None))
                .collect();
            for hex in case.programs {
                let program = bytes(&hex);
                let recipe = IconRecipe::parse(&program)
                    .unwrap()
                    .unwrap_or_else(|| panic!("unsupported {name}"));
                let icon = recipe
                    .replay_with((32, 32), |slot| {
                        let (bytes, delays): &(Vec<u8>, Option<Vec<_>>) = &slots[slot as usize];
                        Ok((bytes.clone(), delays.as_deref()))
                    })
                    .unwrap()
                    .unwrap();
                let png = icons::encode_dmi(&icon).unwrap();
                super::super::resources::validate_dmi(&png).unwrap();
                slots.push((png, Some(icon.single_frame_delays().collect())));
            }
            let actual = dm::dmi::Metadata::from_bytes(&slots.last().unwrap().0).unwrap();
            let expected = dm::dmi::Metadata::from_file(&dir.join(case.reference)).unwrap();
            if actual.1 != expected.1 {
                errors.push(format!(
                    "{name} metadata: {:?} != {:?}",
                    actual.1, expected.1
                ));
            } else {
                let a = icons::decode_icon(actual.0, actual.1);
                let b = icons::decode_icon(expected.0, expected.1);
                for ((state, actual), (_, expected)) in a.states.iter().zip(&b.states) {
                    let pixels = actual.images.iter().flat_map(|img| img.iter());
                    let reference = expected.images.iter().flat_map(|img| img.iter());
                    if let Some((i, (a, b))) =
                        pixels.zip(reference).enumerate().find(|(_, (a, b))| a != b)
                    {
                        errors.push(format!("{name} state {state:?} pixel {i}: {a:?} != {b:?}"));
                    }
                }
            }
        }
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }

    #[test]
    fn unfiltered_selector_retains_both_movement_states() {
        let cases = samples();
        let mut program = bytes(&cases["move_animated"].ddmi);
        let selector = program.len() - 1;
        let source = include_bytes!("../../../tests/native/dynamic-icon/ddmi/stock/moving.dmi");
        program[selector] = ALL;
        let icon = IconRecipe::parse(&program)
            .unwrap()
            .unwrap()
            .replay(source)
            .unwrap()
            .unwrap();
        assert_eq!(
            icon.states
                .iter()
                .map(|(_, s)| s.movement)
                .collect::<Vec<_>>(),
            [false, true]
        );
        program[selector] = 2;
        assert!(IconRecipe::parse(&program).unwrap().is_none());
    }

    #[test]
    fn unsupported_operations_do_not_replay_a_partial_icon() {
        let cases = samples();
        let selected = bytes(&cases["body"].ddmi);
        let mut data = bytes(&cases["overlap"].ddmi);
        const BOX_LEN: usize = 14;
        let offset = selected.len();
        assert_eq!(data.len(), offset + 4 * BOX_LEN);
        let original = data.clone();
        assert!(IconRecipe::parse(&data[..data.len() - 1]).is_err());
        for (index, value) in [(8, 2), (offset - 3, 8), (offset + 3 * BOX_LEN + 5, 0)] {
            data[index] = value;
            assert!(IconRecipe::parse(&data).unwrap().is_none());
            data[index] = original[index];
        }
    }

    #[test]
    fn oversize_atlas_and_excessive_overdraw_are_omitted() {
        let cases = samples();
        let data = bytes(&cases["body"].ddmi);
        let recipe = IconRecipe::parse(&data).unwrap().unwrap();
        // Only IHDR inspection is needed to decline a large validated source.
        let source = include_bytes!("../../../tests/native/equipment.dmi");
        let mut png = source[..33].to_vec();
        png[16..20].copy_from_slice(&2049u32.to_be_bytes());
        png[20..24].copy_from_slice(&2048u32.to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(&png[12..29]);
        png[29..33].copy_from_slice(&crc.sum().to_be_bytes());
        assert!(recipe.replay(&png).unwrap().is_none());

        let mut program = data;
        let box_op = [3, 1, 2, 3, 255, 0x49, 1, 0, 1, 0, 32, 0, 32, 0];
        for _ in 0..=MAX_WORK_PIXELS / (32 * 32) {
            program.extend(box_op);
        }
        let len = (program.len() - 8) as u32;
        program[4..8].copy_from_slice(&len.to_le_bytes());
        let recipe = IconRecipe::parse(&program).unwrap().unwrap();
        assert!(recipe.replay(source).unwrap().is_none());
        let ordinary = bytes(&cases["red"].ddmi);
        assert!(IconRecipe::parse(&ordinary)
            .unwrap()
            .unwrap()
            .replay(source)
            .unwrap()
            .is_some());
    }

    #[test]
    fn nonfinite_rotation_and_oversized_geometry_are_omitted() {
        let cases = samples();
        let source = include_bytes!("../../../tests/native/equipment.dmi");
        let mut scale = bytes(&cases["body"].ddmi);
        scale.extend([0x4b, 0xff, 0xff, 0xff, 0xff]);
        let len = (scale.len() - 8) as u32;
        scale[4..8].copy_from_slice(&len.to_le_bytes());
        assert!(IconRecipe::parse(&scale)
            .unwrap()
            .unwrap()
            .replay(source)
            .unwrap()
            .is_none());
        let mut turn = scale;
        let len = turn.len();
        turn[len - 5] = 0x45;
        for angle in [f32::NAN, f32::INFINITY] {
            turn[len - 4..].copy_from_slice(&angle.to_le_bytes());
            assert!(IconRecipe::parse(&turn).unwrap().is_none());
        }
    }

    #[test]
    fn narrow_icons_can_use_the_static_dimension_limit() {
        let (w, h) = (8192, 8);
        let source = crate::icons::encode_dmi(&Icon {
            w,
            h,
            states: vec![("body".to_owned(), Sprite::empty(w, h))],
        })
        .unwrap();
        super::super::resources::validate_dmi(&source).unwrap();
        let data = bytes(&samples()["body"].ddmi);
        let recipe = IconRecipe::parse(&data).unwrap().unwrap();
        let icon = recipe.replay(&source).unwrap().unwrap();
        assert_eq!((icon.w, icon.h), (w, h));
    }
}
