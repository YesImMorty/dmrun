//! DMI sprite-sheet metadata and PNG bitmap loading.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Display};
use std::io::{self, Read};
use std::path::Path;

use lodepng::{Decoder, RGBA};

mod png;

pub const MAX_PNG_BYTES: usize = 32 << 20;
pub const MAX_PNG_DIMENSION: usize = 16_384;
pub const MAX_PNG_METADATA: usize = 1 << 20;
pub const MAX_DMI_SPRITES: usize = 65_536;

fn fix_case(path: &Path) -> Cow<'_, Path> {
    #[cfg(windows)]
    {
        Cow::Borrowed(path)
    }
    #[cfg(not(windows))]
    {
        if path.exists() {
            return Cow::Borrowed(path);
        }
        let normalized_owned;
        let target: &Path = if let Some(raw) = path.to_str().filter(|s| s.contains('\\')) {
            normalized_owned = std::path::PathBuf::from(raw.replace('\\', "/"));
            if normalized_owned.exists() {
                return Cow::Owned(normalized_owned);
            }
            &normalized_owned
        } else {
            path
        };
        let base = target
            .ancestors()
            .skip(1)
            .find(|p| p.exists())
            .unwrap_or(Path::new(""));
        let Ok(rel) = target.strip_prefix(base) else {
            return Cow::Borrowed(path);
        };
        let mut resolved = base.to_owned();
        for component in rel.components() {
            resolved.push(component);
            let std::path::Component::Normal(name) = component else {
                continue;
            };
            if resolved != target && resolved.exists() {
                continue;
            }
            resolved.pop();
            let parent = if resolved.as_os_str().is_empty() {
                Path::new(".")
            } else {
                &resolved
            };
            let Ok(entries) = parent.read_dir() else {
                return Cow::Borrowed(path);
            };
            let want = name.to_ascii_lowercase();
            let mut matched = None;
            for entry in entries.flatten() {
                let spelling = entry.file_name();
                if spelling.to_ascii_lowercase() == want {
                    if matched.is_some() {
                        return Cow::Borrowed(path);
                    }
                    matched = Some(spelling);
                }
            }
            let Some(spelling) = matched else {
                return Cow::Borrowed(path);
            };
            resolved.push(spelling);
        }
        Cow::Owned(resolved)
    }
}

/// Inspect a GIF87a/GIF89a header's logical screen `(width, height)` in pixels.
fn inspect_gif_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 10 || !(data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a")) {
        return None;
    }
    let width = u32::from(u16::from_le_bytes([data[6], data[7]]));
    let height = u32::from(u16::from_le_bytes([data[8], data[9]]));
    if width == 0
        || height == 0
        || width as usize > MAX_PNG_DIMENSION
        || height as usize > MAX_PNG_DIMENSION
    {
        return None;
    }
    Some((width, height))
}

/// Read a PNG without allocating from an unchecked file size.
pub fn read_png(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_PNG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_PNG_BYTES {
        return Err(invalid_data("PNG file too large"));
    }
    Ok(bytes)
}

/// A state name plus its zero-based occurrence index among states with that name.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone)]
pub struct StateIndex(String, u32);

impl Display for StateIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.1 == 0 {
            f.write_str(&self.0)
        } else {
            write!(f, "{} ({})", self.0, self.1)
        }
    }
}

impl From<String> for StateIndex {
    fn from(name: String) -> Self { Self(name, 0) }
}

impl From<&str> for StateIndex {
    fn from(name: &str) -> Self { Self(name.to_owned(), 0) }
}

/// The two-dimensional facing subset of BYOND's direction type.
#[derive(Debug, Default, Clone, Copy, Eq, PartialEq, Hash)]
pub enum Dir {
    North = 1,
    #[default]
    South = 2,
    East = 4,
    West = 8,
    Northeast = 5,
    Northwest = 9,
    Southeast = 6,
    Southwest = 10,
}

impl Dir {
    pub const CARDINALS: &'static [Dir] = &[Dir::North, Dir::South, Dir::East, Dir::West];
    pub const DIAGONALS: &'static [Dir] = &[Dir::Northeast, Dir::Northwest, Dir::Southeast, Dir::Southwest];
    pub const ALL: &'static [Dir] = &[
        Dir::North, Dir::South, Dir::East, Dir::West,
        Dir::Northeast, Dir::Northwest, Dir::Southeast, Dir::Southwest,
    ];

    pub fn from_int(value: i32) -> Option<Self> {
        Some(match value {
            1 => Self::North, 2 => Self::South, 4 => Self::East, 8 => Self::West,
            5 => Self::Northeast, 9 => Self::Northwest, 6 => Self::Southeast, 10 => Self::Southwest,
            _ => return None,
        })
    }

    pub fn to_int(self) -> i32 { self as i32 }
    pub fn contains(self, other: Self) -> bool { self.to_int() & other.to_int() != 0 }
    pub fn is_diagonal(self) -> bool { matches!(self, Self::Northeast | Self::Northwest | Self::Southeast | Self::Southwest) }

    pub fn flip(self) -> Self {
        match self {
            Self::North => Self::South, Self::South => Self::North,
            Self::East => Self::West, Self::West => Self::East,
            Self::Northeast => Self::Southwest, Self::Northwest => Self::Southeast,
            Self::Southeast => Self::Northwest, Self::Southwest => Self::Northeast,
        }
    }

    pub fn flip_ns(self) -> Self {
        match self {
            Self::North => Self::South, Self::South => Self::North,
            Self::East => Self::East, Self::West => Self::West,
            Self::Northeast => Self::Southeast, Self::Northwest => Self::Southwest,
            Self::Southeast => Self::Northeast, Self::Southwest => Self::Northwest,
        }
    }

    pub fn flip_ew(self) -> Self {
        match self {
            Self::North => Self::North, Self::South => Self::South,
            Self::East => Self::West, Self::West => Self::East,
            Self::Northeast => Self::Northwest, Self::Northwest => Self::Northeast,
            Self::Southeast => Self::Southwest, Self::Southwest => Self::Southeast,
        }
    }

    pub fn clockwise_45(self) -> Self {
        match self {
            Self::North => Self::Northeast, Self::Northeast => Self::East,
            Self::East => Self::Southeast, Self::Southeast => Self::South,
            Self::South => Self::Southwest, Self::Southwest => Self::West,
            Self::West => Self::Northwest, Self::Northwest => Self::North,
        }
    }

    pub fn counterclockwise_45(self) -> Self {
        match self {
            Self::North => Self::Northwest, Self::Northeast => Self::North,
            Self::East => Self::Northeast, Self::Southeast => Self::East,
            Self::South => Self::Southeast, Self::Southwest => Self::South,
            Self::West => Self::Southwest, Self::Northwest => Self::West,
        }
    }

    pub fn clockwise_90(self) -> Self {
        match self {
            Self::North => Self::East, Self::East => Self::South,
            Self::South => Self::West, Self::West => Self::North,
            Self::Northeast => Self::Southeast, Self::Northwest => Self::Northeast,
            Self::Southeast => Self::Southwest, Self::Southwest => Self::Northeast,
        }
    }

    pub fn counterclockwise_90(self) -> Self {
        match self {
            Self::North => Self::West, Self::East => Self::North,
            Self::South => Self::East, Self::West => Self::South,
            Self::Northeast => Self::Northwest, Self::Northwest => Self::Southwest,
            Self::Southeast => Self::Northeast, Self::Southwest => Self::Southeast,
        }
    }

    /// Offset in BYOND coordinates, where north and east are positive.
    pub fn offset(self) -> (i32, i32) {
        match self {
            Self::North => (0, 1), Self::South => (0, -1),
            Self::East => (1, 0), Self::West => (-1, 0),
            Self::Northeast => (1, 1), Self::Northwest => (-1, 1),
            Self::Southeast => (1, -1), Self::Southwest => (-1, -1),
        }
    }
}

/// Embedded metadata describing a DMI sprite sheet's layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Metadata {
    pub width: u32,
    pub height: u32,
    pub states: Vec<State>,
    pub state_names: BTreeMap<StateIndex, usize>,
}

/// Metadata belonging to one icon state.
#[derive(Debug, Clone)]
pub struct State {
    pub name: String,
    pub movement: bool,
    pub offset: usize,
    pub loop_: u32,
    pub duplicate_index: u32,
    pub rewind: bool,
    pub dirs: Dirs,
    pub frames: Frames,
}

impl PartialEq for State {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.movement == other.movement
            && self.loop_ == other.loop_
            && self.duplicate_index == other.duplicate_index
            && self.rewind == other.rewind
            && self.dirs == other.dirs
            && self.frames == other.frames
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dirs { One, Four, Eight }

impl Dirs {
    pub fn count(self) -> usize {
        match self { Self::One => 1, Self::Four => 4, Self::Eight => 8 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Frames { One, Count(usize), Delays(Vec<f32>) }

impl Frames {
    pub fn count(&self) -> usize {
        match self { Self::One => 1, Self::Count(count) => *count, Self::Delays(delays) => delays.len() }
    }

    /// Delay in deciseconds. Out-of-range indices use the final frame's delay.
    pub fn delay(&self, index: usize) -> f32 {
        match self {
            Self::One | Self::Count(_) => 1.0,
            Self::Delays(delays) => delays.get(index).copied().or_else(|| delays.last().copied()).unwrap_or(1.0),
        }
    }
}

impl Metadata {
    /// Decode a PNG/DMI file and parse its optional `Description` chunk.
    pub fn from_file(path: &Path) -> io::Result<(lodepng::Bitmap<RGBA>, Self)> {
        let path = fix_case(path);
        Self::from_bytes(&read_png(path.as_ref())?)
    }

    pub fn from_bytes(data: &[u8]) -> io::Result<(lodepng::Bitmap<RGBA>, Self)> {
        let (_, _, metadata) = Self::inspect(data)?;
        let mut decoder = Decoder::new();
        decoder.info_raw_mut().colortype = lodepng::ColorType::RGBA;
        decoder.info_raw_mut().set_bitdepth(8);
        decoder.read_text_chunks(false);
        match decoder.decode(data).map_err(io::Error::other)? {
            lodepng::Image::RGBA(bitmap) => Ok((bitmap, metadata)),
            _ => Err(invalid_data("not RGBA")),
        }
    }

    /// Verify both compressed streams without storing decoded pixels.
    pub fn inspect(data: &[u8]) -> io::Result<(usize, usize, Self)> {
        let (w, h, mut meta) = png::inspect(data, true).map_err(io::Error::other)?;
        meta.validate_layout(w, h)?;
        Ok((w, h, meta))
    }

    /// Inspect a sprite sheet layout for callers that load pixels lazily.
    pub fn inspect_layout(data: &[u8]) -> io::Result<Self> {
        if let Some((w, h)) = inspect_gif_dimensions(data) {
            return Ok(Self {
                width: w,
                height: h,
                states: Vec::new(),
                state_names: BTreeMap::new(),
            });
        }
        let (w, h, mut meta) = png::inspect(data, false).map_err(io::Error::other)?;
        meta.validate_layout(w, h)?;
        Ok(meta)
    }

    /// Read the declared metadata for tools that inspect or edit it.
    /// These tools also handle files whose pixels have yet to be updated.
    pub fn read_description(path: &Path) -> io::Result<Self> {
        let bytes = read_png(fix_case(path).as_ref())?;
        png::inspect(&bytes, false).map(|(_, _, meta)| meta).map_err(io::Error::other)
    }

    fn validate_layout(&mut self, width: usize, height: usize) -> io::Result<()> {
        if let Some(last) = self.states.last() {
            let cells = (width / self.width as usize) * (height / self.height as usize);
            if last.offset + last.num_sprites() > cells {
                return Err(invalid_data("DMI states exceed sprite sheet"));
            }
        } else {
            (self.width, self.height) = (width as u32, height as u32);
        }
        Ok(())
    }

    /// Parse the contents of a DMI `Description` text chunk.
    pub fn meta_from_str(data: &str) -> io::Result<Self> { parse_metadata(data) }

    pub fn rect_of(&self, bitmap_width: u32, icon_state: &StateIndex, dir: Dir, frame: u32) -> Option<(u32, u32, u32, u32)> {
        if self.states.is_empty() {
            return Some((0, 0, self.width, self.height));
        }
        let state = self.get_icon_state(icon_state)?;
        if frame as usize >= state.frames.count() { return None; }
        let icon_index = state.index_of_frame(dir, frame);
        let icon_count = bitmap_width.checked_div(self.width)?;
        if icon_count == 0 { return None; }
        let (icon_x, icon_y) = (icon_index % icon_count, icon_index / icon_count);
        Some((icon_x.checked_mul(self.width)?, icon_y.checked_mul(self.height)?, self.width, self.height))
    }

    pub fn get_icon_state(&self, icon_state: &StateIndex) -> Option<&State> {
        self.state_names.get(icon_state).map(|&index| &self.states[index])
    }
}

impl State {
    pub fn is_animated(&self) -> bool {
        match self.frames { Frames::One | Frames::Count(1) => false, Frames::Count(_) | Frames::Delays(_) => true }
    }

    pub fn num_sprites(&self) -> usize { self.dirs.count() * self.frames.count() }

    pub fn index_of_dir(&self, dir: Dir) -> u32 {
        let dir_idx = match (self.dirs, dir) {
            (Dirs::Eight, Dir::Northwest) => 7,
            (Dirs::Eight, Dir::Northeast) => 6,
            (Dirs::Eight, Dir::Southwest) => 5,
            (Dirs::Eight, Dir::Southeast) => 4,
            (_, Dir::West) => 3,
            (_, Dir::East) => 2,
            (_, Dir::North) => 1,
            (_, _) => 0,
        };
        self.offset as u32 + dir_idx
    }

    pub fn index_of_frame(&self, dir: Dir, frame: u32) -> u32 { self.index_of_dir(dir) + frame * self.dirs.count() as u32 }
    pub fn get_state_name_index(&self) -> StateIndex { StateIndex(self.name.clone(), self.duplicate_index) }
}

fn invalid_data(message: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message.into()) }

fn next_line<'a>(rest: &mut &'a str) -> Option<&'a str> {
    if rest.is_empty() { return None; }
    let end = rest.find('\n').map_or(rest.len(), |i| i + 1);
    let (line, tail) = rest.split_at(end);
    *rest = tail;
    Some(line)
}

fn parse_metadata(data: &str) -> io::Result<Metadata> {
    if data.len() > MAX_PNG_METADATA { return Err(invalid_data("DMI metadata too large")); }
    let data = data.strip_prefix('\u{feff}').unwrap_or(data);
    let mut metadata = Metadata { width: 32, height: 32, states: Vec::new(), state_names: BTreeMap::new() };
    if data.is_empty() { return Ok(metadata) }
    // Keep the unconsumed suffix so even multiline names can be borrowed
    // verbatim from the original description.
    let mut lines = data;
    if next_line(&mut lines).map(str::trim) != Some("# BEGIN DMI") || next_line(&mut lines).map(str::trim) != Some("version = 4.0") {
        return Err(invalid_data("DMI metadata must start with # BEGIN DMI and version = 4.0"));
    }

    let mut state: Option<State> = None;
    let mut frames_so_far = 0usize;
    let mut duplicates: HashMap<Cow<str>, u32> = HashMap::new();
    let mut ended = false;
    while let Some(raw) = next_line(&mut lines) {
        let text = raw.trim();
        if text == "# END DMI" {
            ended = true;
            break;
        }
        if text.is_empty() || text.starts_with('#') { continue }
        let (key, value) = text.split_once('=').ok_or_else(|| invalid_data(format!("expected key = value: {text}")))?;
        let key = key.trim();
        let value = value.trim();
        match key {
            "width" => metadata.width = value.parse().map_err(|_| invalid_data("invalid width"))?,
            "height" => metadata.height = value.parse().map_err(|_| invalid_data("invalid height"))?,
            "state" => {
                if let Some(previous) = state.take() {
                    frames_so_far = sprite_end(&previous)?;
                    metadata.states.push(previous);
                }
                // Use the original line so whitespace and line endings inside
                // an open quote survive unchanged (including metadata-like text).
                let (_, rhs) = raw.split_once('=').unwrap();
                let mut part = rhs.trim_start().strip_prefix('"').ok_or_else(|| invalid_data("state name must be quoted"))?;
                let start = data.len() - lines.len() - part.len();
                let name = loop {
                    if let Some(last) = part.trim_end().strip_suffix('"') {
                        let end = data.len() - lines.len() - (part.len() - last.len());
                        break &data[start..end];
                    }
                    part = next_line(&mut lines).ok_or_else(|| invalid_data("unterminated quoted state name"))?;
                };
                let name = unescape_name(name);
                let duplicate = duplicates.entry(name.clone()).or_insert(0);
                let new_state = State {
                    offset: frames_so_far,
                    name: name.into_owned(),
                    loop_: 0,
                    duplicate_index: *duplicate,
                    rewind: false,
                    movement: false,
                    dirs: Dirs::One,
                    frames: Frames::One,
                };
                metadata.state_names.entry(new_state.get_state_name_index()).or_insert(metadata.states.len());
                *duplicate += 1;
                state = Some(new_state);
            }
            "dirs" => {
                let state = state.as_mut().ok_or_else(|| invalid_data("dirs outside a state"))?;
                state.dirs = match value.parse::<u8>().map_err(|_| invalid_data("invalid dirs"))? {
                    1 => Dirs::One, 4 => Dirs::Four, 8 => Dirs::Eight,
                    _ => return Err(invalid_data("dirs must be 1, 4, or 8")),
                };
                sprite_end(state)?;
            }
            "frames" => {
                let state = state.as_mut().ok_or_else(|| invalid_data("frames outside a state"))?;
                if !matches!(state.frames, Frames::One) { return Err(invalid_data("duplicate frames")); }
                let count = value.parse::<usize>().map_err(|_| invalid_data("invalid frames"))?;
                if !(1..=MAX_DMI_SPRITES / state.dirs.count()).contains(&count)
                    || state.offset + state.dirs.count() * count > MAX_DMI_SPRITES
                {
                    return Err(invalid_data("invalid DMI frame count"));
                }
                state.frames = Frames::Count(count);
            }
            "delay" => {
                let state = state.as_mut().ok_or_else(|| invalid_data("delay outside a state"))?;
                let declared = match state.frames {
                    Frames::One => None,
                    Frames::Count(count) => Some(count),
                    Frames::Delays(_) => return Err(invalid_data("duplicate delay")),
                };
                // Most sheets use only unit delays. Materialize a vector only
                // on the first non-unit value within the actual frame range.
                let mut delays = Vec::new();
                let mut count = 0;
                for item in value.split(',') {
                    if count == MAX_DMI_SPRITES { return Err(invalid_data("too many DMI delays")); }
                    let delay: f32 = item.trim().parse().map_err(|_| invalid_data("invalid delay"))?;
                    if !delay.is_finite() || delay < 0.0 {
                        return Err(invalid_data("delay must be finite and nonnegative"));
                    }
                    if count < declared.unwrap_or(MAX_DMI_SPRITES) && (delay != 1.0 || !delays.is_empty()) {
                        if delays.is_empty() {
                            delays.reserve_exact(declared.unwrap_or(count + 1));
                            delays.resize(count, 1.0);
                        }
                        delays.push(delay);
                    }
                    count += 1;
                }
                let frames = declared.unwrap_or(count);
                state.frames = if let Some(&last) = delays.last() {
                    delays.resize(frames, last);
                    Frames::Delays(delays)
                } else {
                    Frames::Count(frames)
                };
                sprite_end(state)?;
            }
            "loop" => state.as_mut().ok_or_else(|| invalid_data("loop outside a state"))?.loop_ = value.parse().map_err(|_| invalid_data("invalid loop"))?,
            "rewind" => state.as_mut().ok_or_else(|| invalid_data("rewind outside a state"))?.rewind = value.parse::<u8>().map_err(|_| invalid_data("invalid rewind"))? != 0,
            "movement" => state.as_mut().ok_or_else(|| invalid_data("movement outside a state"))?.movement = value.parse::<u8>().map_err(|_| invalid_data("invalid movement"))? != 0,
            "hotspot" => {}
            _ => return Err(invalid_data(format!("unknown DMI field {key:?}"))),
        }
    }
    if !ended { return Err(invalid_data("DMI metadata is missing # END DMI")); }
    if !(1..=MAX_PNG_DIMENSION as u32).contains(&metadata.width)
        || !(1..=MAX_PNG_DIMENSION as u32).contains(&metadata.height)
    {
        return Err(invalid_data("invalid DMI cell dimensions"));
    }
    if let Some(state) = state {
        sprite_end(&state)?;
        metadata.states.push(state);
    }
    Ok(metadata)
}

/// BYOND drops every escaping backslash, whatever follows it.
fn unescape_name(raw: &str) -> Cow<'_, str> {
    if !raw.contains('\\') { return raw.into(); }
    let mut name = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        name.push(if ch == '\\' { chars.next().unwrap_or(ch) } else { ch });
    }
    name.into()
}

/// Spell a state name for the quoted `state = "..."` field.
pub fn escape_name(name: &str) -> String {
    name.replace('\\', "\\\\").replace('"', "\\\"")
}

fn sprite_end(state: &State) -> io::Result<usize> {
    let end = state.offset + state.num_sprites();
    if end > MAX_DMI_SPRITES {
        return Err(invalid_data("DMI sprite count exceeds limit"));
    }
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn dmi_metadata_budgets_account_for_all_directions_and_states() {
        let header = "# BEGIN DMI\nversion = 4.0\nstate = \"test\"\n";
        for fields in [
            "width = 0",
            "height = 4294967295",
            "dirs = 8\nframes = 9000\ndelay = 2",
            "frames = 9000\ndirs = 8",
            "frames = 65536\nstate = \"second\"\nframes = 1",
            "frames = 4294967295\ndelay = 1",
        ] {
            let text = format!("{header}{fields}\n# END DMI\n");
            assert!(Metadata::meta_from_str(&text).is_err(), "{fields}");
        }
    }

    #[test]
    fn state_names_are_unescaped_once() {
        for name in ["plain", r#"q"q"#, r"b\b", r"end\", r#"\"#, "two\nlines"] {
            let text = format!("# BEGIN DMI\nversion = 4.0\nstate = \"{}\"\n# END DMI\n", escape_name(name));
            let metadata = Metadata::meta_from_str(&text).unwrap();
            assert_eq!(metadata.states[0].name, name);
            assert!(metadata.get_icon_state(&name.into()).is_some());
        }
        let metadata = Metadata::meta_from_str("# BEGIN DMI\nversion = 4.0\nstate = \"c\\d\"\n# END DMI\n").unwrap();
        assert_eq!(metadata.states[0].name, "cd");
    }

    #[test]
    fn delays_are_normalized_to_declared_frame_count() {
        let metadata = Metadata::meta_from_str(
            "# BEGIN DMI\nversion = 4.0\nstate = \"animation\"\ndirs = 1\nframes = 3\ndelay = 1,10,200,300\n# END DMI\n",
        ).unwrap();
        let state = &metadata.states[0];
        assert_eq!(state.frames.count(), 3);
        assert_eq!(state.frames.delay(1), 10.0);
        assert_eq!(state.frames.delay(2), 200.0);
        assert_eq!(state.frames.delay(3), 200.0);
    }

    #[test]
    fn quoted_state_names_can_span_lines() {
        let metadata = Metadata::meta_from_str(
            "# BEGIN DMI\nversion = 4.0\nstate = \"a  \r\n# END DMI\n  b\"\nframes = 2\nstate = \"next\"\n# END DMI\n",
        ).unwrap();
        let first = metadata.get_icon_state(&StateIndex::from("a  \r\n# END DMI\n  b")).unwrap();
        assert_eq!(first.frames.count(), 2);
        assert_eq!(metadata.states[1].offset, 2);
        assert!(Metadata::meta_from_str("# BEGIN DMI\nversion = 4.0\nstate = \"unfinished\n").is_err());
    }

    #[test]
    fn duplicate_states_keep_independent_indices() {
        let metadata = Metadata::meta_from_str(
            "# BEGIN DMI\nversion = 4.0\nstate = \"duplicate\"\ndirs = 1\nstate = \"duplicate\"\ndirs = 1\n# END DMI\n",
        ).unwrap();
        assert_eq!(metadata.states.len(), 2);
        assert_eq!(metadata.state_names.len(), 2);
        assert_eq!(metadata.states[1].duplicate_index, 1);
    }

    #[test]
    fn large_state_table_preserves_offsets_duplicates_and_line_endings() {
        let mut data = String::from("\u{feff}# BEGIN DMI\r\nversion = 4.0\r\n");
        for _ in 0..4096 {
            data.push_str("state = \"雪 \r\n x\"  \r\nframes = 3\ndelay = 1,1,1,2\n");
        }
        data.push_str("# END DMI");
        let meta = Metadata::meta_from_str(&data).unwrap();
        assert_eq!(meta.states.len(), 4096);
        let last = meta.get_icon_state(&StateIndex("雪 \r\n x".into(), 4095)).unwrap();
        assert_eq!(last.offset, 4095 * 3);
        assert_eq!(last.frames, Frames::Count(3));
    }

    #[test]
    fn delayed_non_unit_frames_pad_and_discarded_delays_still_validate() {
        let parse = |delays: &str| Metadata::meta_from_str(&format!(
            "# BEGIN DMI\nversion = 4.0\nstate = \"\"\nframes = 4\ndelay = {delays}\n# END DMI"
        ));
        assert_eq!(parse("1,1,2").unwrap().states[0].frames, Frames::Delays(vec![1., 1., 2., 2.]));
        for tail in ["NaN", "-1", "inf", ""] {
            assert!(parse(&format!("1,1,1,1,{tail}")).is_err());
        }
    }
}
