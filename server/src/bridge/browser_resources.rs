//! Per-native-session DreamDaemon 516 browse_rsc cache. Feed every 0x000e
//! (including startup fragments) and each 0x00fe to handle(). Drive one
//! 0x003c slot request at a time with next_request(), after DMI preload.
//! While downloading(), dispatch 0x009f to handle() and send its optional
//! 13-byte acknowledgement as 0x009f. Pump next_request() again afterwards.
//! Defer cache-dependent browse output until ready(). On error close the
//! session. The HTTP handler looks up an exact alias in this session only.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;

use anyhow::{bail, ensure, Context, Result};
use flate2::bufread::GzDecoder;
use serde_json::{json, Value};
use tempfile::{NamedTempFile, TempDir};

use super::resources::{
    decode_record_bytes, is_browser_media, is_preloaded_kind, sound_extension, word, Transfer, TransferStep, DYNAMIC_ICON,
    FLAGGED_ID_STATE, ICON, MAX_ICON, PNG, SOUND,
};

const MAX_SLOTS: usize = 262_144;
const MAX_ALIASES: usize = 16_384;
const MAX_FILE: usize = 64 << 20;
const MAX_SESSION: usize = 1024 << 20;
const ARCHIVE_OVERHEAD: usize = 1 << 20;
const ACTION: &[u8] = b"##action=load_rsc\0";
const OUTPUT_ACTION: &[u8] = b"##action=output_file;window=";
const BROWSE_ACTION: &[u8] = b"##action=browse_file;options=";
const MAX_OUTPUT_FILES: usize = 16;
const MAX_OUTPUT_BYTES: usize = 4 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Resource {
    id: u32,
    kind: u8,
}

#[derive(Clone, Copy)]
enum Encoding {
    Direct { flagged: bool, sound_ext: &'static str },
    Archive,
}

impl Resource {
    fn is_media(self) -> bool {
        matches!(self.kind, ICON | DYNAMIC_ICON | SOUND)
    }
}

struct Download {
    resource: Resource,
    transfer: Option<(Transfer, Encoding)>,
}

pub(super) struct MediaDownload {
    pub kind: u8,
    pub id: u32,
    pub sound_ext: &'static str,
    pub file: NamedTempFile,
}

enum FileAction {
    Output(String),
    Browse { options: String, alias: String, display: bool },
}

struct PushedFile {
    transfer: Transfer,
    action: FileAction,
    tag: u8,
}

pub(super) enum PushStep {
    Ack([u8; 13]),
    Complete(Option<Value>),
}

pub struct BrowserResources {
    dir: TempDir,
    slots: Vec<Resource>,
    aliases: HashMap<String, Resource>,
    // A completed recipe without a supported rendering has no public file.
    files: HashMap<Resource, Option<PathBuf>>,
    pending_media: HashSet<Resource>,
    scheduled: HashSet<Resource>,
    queue: VecDeque<u32>,
    active: Option<Download>,
    stored: usize,
    finished_media: Option<MediaDownload>,
    finished_png: Option<(u32, PathBuf)>,
    media_queue: VecDeque<u32>,
    pushed_files: HashMap<u32, PushedFile>,
    failed: bool,
}

impl BrowserResources {
    /// Keep the files outside the public document root. The HTTP route opens
    /// them through this object's alias table. Dropping it releases all files.
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            dir: tempfile::tempdir()?,
            slots: Vec::new(),
            aliases: HashMap::new(),
            files: HashMap::new(),
            pending_media: HashSet::new(),
            scheduled: HashSet::new(),
            queue: VecDeque::new(),
            active: None,
            stored: 0,
            finished_media: None,
            finished_png: None,
            media_queue: VecDeque::new(),
            pushed_files: HashMap::new(),
            failed: false,
        })
    }

    pub fn queue_media(&mut self, slot: u32) {
        let resource = self.slots[slot as usize];
        debug_assert!(resource.is_media() || resource.kind == PNG);
        if !self.files.contains_key(&resource) && self.scheduled.insert(resource) {
            self.media_queue.push_back(slot);
        }
    }

    pub(super) fn take_media(&mut self) -> Option<MediaDownload> {
        self.finished_media.take()
    }

    pub(super) fn take_png(&mut self) -> Option<(u32, PathBuf)> {
        self.finished_png.take()
    }

    pub(super) fn png_path(&self, slot: u32) -> Option<(u32, PathBuf)> {
        let key = self.slots.get(slot as usize)?;
        if key.kind != PNG {
            return None;
        }
        Some((key.id, self.files.get(key)?.as_ref()?.clone()))
    }

    pub fn waiting_for_ui_files(&self) -> bool {
        !self.queue.is_empty() || !self.pending_media.is_empty()
            || self.active.as_ref().is_some_and(|d| !d.resource.is_media() && d.resource.kind != PNG)
    }

    pub(super) fn publish_previews(&mut self, ids: Vec<u32>, icons: &super::resources::ResourceSession) {
        for id in ids {
            if let Some(path) = icons.rendered_preview(id) {
                let key = Resource { kind: DYNAMIC_ICON, id };
                self.files.insert(key, Some(path));
                self.pending_media.remove(&key);
            }
        }
    }

    pub fn downloading(&self) -> bool {
        self.active.is_some()
    }

    pub fn ready(&self) -> bool {
        !self.failed && self.active.is_none() && self.queue.is_empty() && self.media_queue.is_empty()
    }

    /// The returned file stays readable if the socket disconnects during HTTP.
    pub fn open(&self, alias: &str) -> io::Result<Option<File>> {
        if self.failed {
            return Ok(None);
        }
        self.aliases
            .get(alias)
            .and_then(|key| self.files.get(key))
            .and_then(Option::as_ref)
            .map(File::open)
            .transpose()
    }

    pub(super) fn reuse_preloaded(&mut self, slot: u32, path: Option<PathBuf>) {
        if let Some(&key) = self.slots.get(slot as usize) {
            self.files.entry(key).or_insert(path);
        }
    }

    pub(super) fn publish_sound(&mut self, id: u32, path: PathBuf) {
        self.publish_preloaded(SOUND, id, path);
    }

    pub(super) fn publish_preloaded(&mut self, kind: u8, id: u32, path: PathBuf) {
        let key = Resource { id, kind };
        self.files.insert(key, Some(path));
        self.pending_media.remove(&key);
    }

    /// Return the body of the next 0x003c, or None while awaiting an offer or
    /// data. Serializing requests lets a bulk offer use its own transfer ID.
    #[cfg(test)]
    pub fn next_request(&mut self) -> Option<[u8; 4]> {
        self.next_request_with_media(true)
    }

    pub(super) fn next_request_with_media(&mut self, allow_media: bool) -> Option<[u8; 4]> {
        if self.failed || self.active.is_some() {
            return None;
        }
        // Complete dependencies of already queued game windows before optional
        // map sprites. Both kinds still share a single transfer in flight.
        loop {
            let slot = if allow_media {
                self.queue.pop_front().or_else(|| self.media_queue.pop_front())
            } else {
                let index = self.queue.iter().position(|&slot| !is_preloaded_kind(self.slots[slot as usize].kind))?;
                self.queue.remove(index)
            }?;
            let resource = self.slots[slot as usize];
            if self.files.contains_key(&resource) {
                continue;
            }
            self.active = Some(Download { resource, transfer: None });
            return Some(slot.to_le_bytes());
        }
    }

    pub fn handle(&mut self, kind: u16, body: &[u8]) -> Result<Option<[u8; 13]>> {
        ensure!(!self.failed, "browser resource session aborted");
        let result = self.frame(kind, body);
        if result.is_err() {
            self.failed = true;
            self.active = None;
        }
        result
    }

    /// BYOND can push a document independently of any outstanding slot request.
    /// Only its offer contains the action, so subsequent chunks use the wire ID.
    pub(super) fn receive_push(&mut self, body: &[u8]) -> Result<Option<PushStep>> {
        let id = word(body, 0)?;
        if word(body, 8)? != 0 {
            let Some(file) = self.pushed_files.get_mut(&id) else { return Ok(None) };
            if let TransferStep::Ack(ack) = file.transfer.push(body)? {
                return Ok(Some(PushStep::Ack(ack)));
            }
            let file = self.pushed_files.remove(&id).unwrap();
            return self.install_push(id, file).map(|message| Some(PushStep::Complete(message)));
        }

        let Ok((tag, name, action)) = offer_fields(body) else { return Ok(None) };
        let (action, limit) = if let Some(window) = action.strip_prefix(OUTPUT_ACTION) {
            let window = action_argument(window)?;
            ensure!(
                tag & 0x7f == 0 && !window.is_empty()
                    && !window.chars().any(|c| matches!(c, ';' | '=' | '"')),
                "invalid native file output target"
            );
            (FileAction::Output(window.into()), MAX_OUTPUT_BYTES)
        } else if let Some(options) = action.strip_prefix(BROWSE_ACTION) {
            let options = crate::natives::url_decode(action_argument(options)?);
            ensure!(!options.chars().any(char::is_control), "invalid browse options");
            let mut params = options.split([';', '&']).filter_map(|part| part.split_once('='));
            let alias = params.clone().filter(|(key, _)| key.trim() == "file")
                .map(|(_, value)| value.trim().trim_matches('"')).next_back()
                .unwrap_or_else(|| std::str::from_utf8(name).unwrap_or_default());
            ensure!(valid_alias(alias), "invalid browser alias");
            let alias = alias.to_owned();
            let display = !params.any(|(key, value)| key.trim() == "display" && value.trim() == "0");
            let limit = if display && tag & 0x7f == 0 { MAX_OUTPUT_BYTES } else { MAX_FILE };
            (FileAction::Browse { options, alias, display }, limit)
        } else {
            return Ok(None);
        };
        ensure!(
            self.pushed_files.len() < MAX_OUTPUT_FILES && !self.pushed_files.contains_key(&id)
                && !self.active.as_ref().and_then(|d| d.transfer.as_ref())
                    .is_some_and(|(transfer, _)| transfer.id() == id),
            "conflicting native file transfer"
        );
        let len = word(body, 17)? as usize;
        let transfer = Transfer::start(body, len, limit, self.dir.path())?;
        let ack = transfer.ack();
        self.pushed_files.insert(id, PushedFile { transfer, action, tag });
        Ok(Some(PushStep::Ack(ack)))
    }

    fn install_push(&mut self, id: u32, file: PushedFile) -> Result<Option<Value>> {
        let PushedFile { transfer, action, tag } = file;
        let flagged = tag & 0x80 != 0;
        let len = transfer.raw_len;
        let kind = tag & 0x7f;
        match action {
            FileAction::Output(window) => {
                let mut bytes = Vec::with_capacity(len);
                copy_payload(transfer.file, len, id, flagged, &mut bytes)?;
                Ok(Some(json!({
                    "t": "browse", "options": format!("window={window}"),
                    "html": String::from_utf8_lossy(&bytes),
                })))
            }
            FileAction::Browse { options, alias, display } => {
                let key = Resource { id, kind };
                let mut file = NamedTempFile::new_in(self.dir.path())?;
                copy_payload(transfer.file, len, id, flagged, file.as_file_mut())?;
                let html = if !display {
                    None
                } else if kind == 0 {
                    let mut bytes = Vec::with_capacity(len);
                    file.reopen()?.read_to_end(&mut bytes)?;
                    Some(String::from_utf8_lossy(&bytes).into_owned())
                } else {
                    let url = alias.split('/').map(|part| crate::natives::url_encode(part).replace('+', "%20"))
                        .collect::<Vec<_>>().join("/");
                    Some(format!("<img src=\"{url}\">"))
                };
                if !self.files.contains_key(&key) {
                    ensure!(len <= MAX_SESSION - self.stored, "browser file exceeds limit");
                    let path = self.dir.path().join(format!("{kind:02x}-{id:08x}"));
                    file.persist(&path)?;
                    self.files.insert(key, Some(path));
                    self.stored += len;
                }
                self.bind_alias(&alias, key)?;
                Ok(html.map(|html| json!({ "t": "browse", "options": options, "html": html })))
            }
        }
    }

    fn bind_alias(&mut self, name: &str, key: Resource) -> Result<()> {
        ensure!(valid_alias(name), "invalid browser alias");
        ensure!(
            self.aliases.len() < MAX_ALIASES || self.aliases.contains_key(name),
            "browser alias limit"
        );
        self.aliases.insert(name.into(), key);
        Ok(())
    }

    fn frame(&mut self, kind: u16, body: &[u8]) -> Result<Option<[u8; 13]>> {
        match kind {
            0x000e => {
                ensure!(
                    body.len() % 5 == 0 && body.len() / 5 <= MAX_SLOTS - self.slots.len(),
                    "invalid resource table fragment"
                );
                for row in body.chunks_exact(5) {
                    self.slots.push(Resource {
                        id: word(row, 0)?,
                        kind: row[4],
                    });
                }
            }
            0x00fe => {
                let slot = word(body, 0)?;
                let key = *self
                    .slots
                    .get(slot as usize)
                    .context("browser alias references an unknown slot")?;
                ensure!(
                    is_browser_media(key.kind) || matches!(key.kind, 0 | SOUND | DYNAMIC_ICON),
                    "unsupported browse_rsc type {}",
                    key.kind
                );
                let name = body[4..]
                    .strip_suffix(&[0])
                    .context("unterminated browser alias")?;
                let name = std::str::from_utf8(name)?;
                if key.kind == DYNAMIC_ICON {
                    ensure!(name.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("png")),
                        "unsupported dynamic icon alias");
                }
                self.bind_alias(name, key)?;
                if matches!(key.kind, SOUND | DYNAMIC_ICON | PNG) && !self.files.contains_key(&key) {
                    self.pending_media.insert(key);
                }
                if !self.files.contains_key(&key) && self.scheduled.insert(key) {
                    self.queue.push_back(slot);
                }
            }
            0x009f => return self.receive(body),
            _ => bail!("unexpected browser resource frame {kind}"),
        }
        Ok(None)
    }

    fn receive(&mut self, body: &[u8]) -> Result<Option<[u8; 13]>> {
        let active = self
            .active
            .as_mut()
            .context("unsolicited browser resource")?;
        if word(body, 8)? == 0 {
            ensure!(
                active.transfer.is_none(),
                "duplicate browser resource offer"
            );
            let (packed_len, encoding) = offer(body, active.resource)?;
            ensure!(!self.pushed_files.contains_key(&word(body, 0)?), "conflicting resource transfer IDs");
            let transfer = Transfer::start(
                body,
                packed_len,
                MAX_FILE + ARCHIVE_OVERHEAD,
                self.dir.path(),
            )?;
            if matches!(encoding, Encoding::Direct { .. }) {
                ensure!(
                    packed_len <= MAX_FILE && packed_len <= MAX_SESSION - self.stored,
                    "browser file exceeds limit"
                );
            }
            let ack = transfer.ack();
            active.transfer = Some((transfer, encoding));
            return Ok(Some(ack));
        }
        let (transfer, _) = active
            .transfer
            .as_mut()
            .context("browser resource part before offer")?;
        if let TransferStep::Ack(ack) = transfer.push(body)? {
            return Ok(Some(ack));
        }

        let (transfer, encoding) = active.transfer.take().unwrap();
        let mut file = NamedTempFile::new_in(self.dir.path())?;
        let file_limit = if matches!(active.resource.kind, ICON | DYNAMIC_ICON) { MAX_ICON } else { MAX_FILE };
        let remaining = file_limit.min(MAX_SESSION - self.stored);
        let (len, sound_ext) = match encoding {
            Encoding::Archive => extract(transfer, active.resource, remaining, file.as_file_mut())?,
            Encoding::Direct { flagged, sound_ext } => {
                ensure!(transfer.raw_len <= remaining, "resource exceeds file limit");
                copy_payload(
                    transfer.file,
                    transfer.raw_len,
                    active.resource.id,
                    flagged,
                    file.as_file_mut(),
                )?;
                (transfer.raw_len, sound_ext)
            }
        };
        let key = active.resource;
        self.pending_media.remove(&key);
        if key.is_media() {
            if key.kind == DYNAMIC_ICON {
                self.files.entry(key).or_insert(None);
            }
            self.finished_media = Some(MediaDownload { kind: key.kind, id: key.id, sound_ext, file });
        } else {
            let path = self.dir.path().join(format!("{:02x}-{:08x}", key.kind, key.id));
            file.persist(&path)?;
            if key.kind == PNG {
                self.finished_png = Some((key.id, path.clone()));
            }
            self.files.insert(key, Some(path));
        }
        self.stored += len;
        self.active = None;
        Ok(None)
    }
}

fn action_argument(bytes: &[u8]) -> Result<&str> {
    let bytes = bytes.strip_suffix(&[0, 0]).context("invalid file action flags")?;
    let text = std::str::from_utf8(bytes)?;
    ensure!(text.len() <= 4096 && !text.chars().any(char::is_control), "invalid file action argument");
    Ok(text)
}

fn valid_alias(name: &str) -> bool {
    name.len() <= 1024
        && !name.chars().any(|c| c.is_control() || matches!(c, '\\' | '?' | '#' | ':' | '%'))
        && name.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

/// A direct offer names the source file. Only 0x00fe assigns a browser alias.
fn offer_fields(body: &[u8]) -> Result<(u8, &[u8], &[u8])> {
    let tag = *body.get(21).context("short browser resource offer")?;
    let rest = &body[22..];
    let end = rest
        .iter()
        .position(|&b| b == 0)
        .context("missing resource name")?;
    ensure!(end <= 4096, "resource name too long");
    Ok((tag, &rest[..end], &rest[end + 1..]))
}

fn offer(body: &[u8], key: Resource) -> Result<(usize, Encoding)> {
    let (tag, name, action) = offer_fields(body)?;
    let flags = action.strip_prefix(ACTION).context("unknown browser transfer action")?;
    match (tag, flags) {
        (10, [1, size @ ..]) if name == b"resources" && size.len() == 4 => {
            Ok((word(size, 0)? as usize, Encoding::Archive))
        }
        (kind, [0]) if kind & 0x7f == key.kind && word(body, 0)? == key.id => Ok((
            word(body, 17)? as usize,
            Encoding::Direct {
                flagged: kind & 0x80 != 0,
                sound_ext: sound_extension(name),
            },
        )),
        _ => bail!("unsupported browser resource offer"),
    }
}

pub(super) fn direct_file_offer(body: &[u8], kind: u8, id: u32) -> Result<(usize, bool, &'static str)> {
    let (len, encoding) = offer(body, Resource { kind, id })?;
    match encoding {
        Encoding::Direct { flagged, sound_ext } => Ok((len, flagged, sound_ext)),
        Encoding::Archive => bail!("expected an individual resource offer"),
    }
}

pub(super) fn copy_payload(src: impl Read, len: usize, id: u32, flagged: bool, dest: &mut impl Write) -> Result<()> {
    let mut src = src.take(len as u64);
    let mut state = id;
    let mut crc = u32::MAX;
    let mut buffer = [0; 16 * 1024];
    while src.limit() > 0 {
        let n = src.read(&mut buffer)?;
        ensure!(n > 0, "truncated browser file");
        let bytes = &mut buffer[..n];
        if flagged {
            decode_record_bytes(bytes, &mut state);
        }
        crc = crate::byond_resources::update_content_id(crc, bytes);
        dest.write_all(bytes)?;
    }
    ensure!(crc == id, "browser resource content ID mismatch");
    Ok(())
}

fn extract(transfer: Transfer, key: Resource, limit: usize, dest: &mut File) -> Result<(usize, &'static str)> {
    let mut stream = BufReader::new(GzDecoder::new(BufReader::new(transfer.file)));
    let mut header = [0; 22];
    stream.read_exact(&mut header)?;
    let flagged = header[5] & 0x80 != 0;
    if flagged {
        let mut state = FLAGGED_ID_STATE;
        decode_record_bytes(&mut header[6..10], &mut state);
    }
    ensure!(
        u64::from(word(&header, 0)?) + 5 == transfer.raw_len as u64
            && header[4] == 1
            && header[5] & 0x7f == key.kind
            && word(&header, 6)? == key.id,
        "wrong record in browser resource archive"
    );
    let len = word(&header, 18)? as usize;
    ensure!(len <= limit, "browser file exceeds limit");
    let mut record = (&mut stream).take(
        transfer
            .raw_len
            .checked_sub(22)
            .context("truncated browser record")? as u64,
    );
    let mut name = Vec::new();
    (&mut record).take(4097).read_until(0, &mut name)?;
    ensure!(
        name.last() == Some(&0) && record.limit() == len as u64,
        "invalid browser resource name or length"
    );
    copy_payload(record, len, key.id, flagged, dest)?;
    ensure!(
        stream.fill_buf()?.is_empty() && stream.into_inner().into_inner().fill_buf()?.is_empty(),
        "invalid browser gzip length"
    );
    Ok((len, sound_extension(&name[..name.len() - 1])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::collections::VecDeque;
    use std::path::Path;

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/native/browser-resources")
    }

    fn trace() -> Vec<(u8, u16, Vec<u8>)> {
        let path = crate::settings::env_var_os("DMRUN_BROWSE_FRAMES")
            .map(PathBuf::from)
            .unwrap_or_else(|| fixture().join("stock.frames"));
        records(&std::fs::read(path).unwrap())
    }

    fn records(mut data: &[u8]) -> Vec<(u8, u16, Vec<u8>)> {
        let mut frames = Vec::new();
        while !data.is_empty() {
            let len = word(data, 3).unwrap() as usize;
            frames.push((
                data[0],
                u16::from_le_bytes([data[1], data[2]]),
                data[7..7 + len].to_vec(),
            ));
            data = &data[7 + len..];
        }
        frames
    }

    #[test]
    fn stock_file_output_can_interleave_with_a_requested_resource() {
        let mut cache = BrowserResources::new().unwrap();
        let mut icons = super::super::resources::ResourceSession::new(cache.dir.path(), "media").unwrap();
        cache.handle(14, &[]).unwrap();
        assert!(icons.request().unwrap().is_none());

        let audio = b"OggS fixture";
        let audio_id = crate::byond_resources::update_content_id(u32::MAX, audio);
        let row = [&audio_id.to_le_bytes()[..], &[SOUND]].concat();
        cache.handle(14, &row).unwrap();
        let (late, _) = icons.announce_late(&row).unwrap();
        cache.queue_media(late[0]);
        assert_eq!(cache.next_request(), Some(0u32.to_le_bytes()));
        assert!(!cache.waiting_for_ui_files());
        cache.handle(254, b"\0\0\0\0sound.ogg\0").unwrap();
        assert!(cache.waiting_for_ui_files());

        let html = b"<p>Typing indicator</p>";
        let html_id = crate::byond_resources::update_content_id(u32::MAX, html);
        let packet = |id, index, trailer: &[u8]| {
            let mut body: Vec<_> = [id, u32::MAX, index, 2]
                .into_iter().flat_map(u32::to_le_bytes).collect();
            body.extend(trailer);
            body
        };
        let offer = |tag, len: usize, action: &[u8]| {
            [&[1][..], &(len as u32).to_le_bytes(), &[tag], action].concat()
        };
        let output = packet(html_id, 0, &offer(0, html.len(),
            b"typing_indicator.html\0##action=output_file;window=commandbar_spy\0\0"));
        let Some(PushStep::Ack(ack)) = cache.receive_push(&output).unwrap() else { panic!("missing output ACK") };
        assert_eq!(word(&ack, 0).unwrap(), html_id);
        let sound = packet(audio_id, 0, &offer(SOUND, audio.len(), b"cue.OGG\0##action=load_rsc\0\0"));
        assert!(cache.receive_push(&sound).unwrap().is_none());
        assert!(cache.handle(159, &sound).unwrap().is_some());
        let part = packet(html_id, 1, &[&[0; 4][..], html].concat());
        let Some(PushStep::Complete(Some(message))) = cache.receive_push(&part).unwrap() else { panic!("missing browse document") };
        assert_eq!(message, json!({"t": "browse", "options": "window=commandbar_spy", "html": "<p>Typing indicator</p>"}));
        let part = packet(audio_id, 1, &[&[0; 4][..], audio].concat());
        assert!(cache.receive_push(&part).unwrap().is_none());
        assert!(cache.handle(159, &part).unwrap().is_none());
        let MediaDownload { kind, id, sound_ext, file } = cache.take_media().unwrap();
        assert_eq!((kind, id, sound_ext), (SOUND, audio_id, "ogg"));
        let sound = icons.install_live_sound(id, sound_ext, file).unwrap();
        cache.publish_sound(id, sound);
        assert_eq!(std::fs::read(cache.dir.path().join(icons.sound_path(0).unwrap())).unwrap(), audio);
        let mut bytes = Vec::new();
        cache.open("sound.ogg").unwrap().unwrap().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, audio);
        assert!(!cache.waiting_for_ui_files());
        assert!(cache.ready());
    }

    #[test]
    fn stock_browse_file_display_zero_publishes_only_the_session_alias() {
        let mut cache = BrowserResources::new().unwrap();
        let bytes = b"\x89PNG\r\n\x1a\nfixture";
        let id = crate::byond_resources::update_content_id(u32::MAX, bytes);
        let mut offer: Vec<_> = [id, u32::MAX, 0, 2].into_iter().flat_map(u32::to_le_bytes).collect();
        offer.push(1);
        offer.extend((bytes.len() as u32).to_le_bytes());
        offer.extend(b"\x06hole.png\0##action=browse_file;options=file%3dloading_screen.gif%3bdisplay%3d0\0\0");
        assert!(matches!(cache.receive_push(&offer).unwrap(), Some(PushStep::Ack(_))));
        assert!(cache.open("loading_screen.gif").unwrap().is_none());
        let mut part: Vec<_> = [id, u32::MAX, 1, 2, 0].into_iter().flat_map(u32::to_le_bytes).collect();
        part.extend(bytes);
        assert!(matches!(cache.receive_push(&part).unwrap(), Some(PushStep::Complete(None))));
        let mut loaded = Vec::new();
        cache.open("loading_screen.gif").unwrap().unwrap().read_to_end(&mut loaded).unwrap();
        assert_eq!(loaded, bytes);
        assert!(cache.open("hole.png").unwrap().is_none());
    }

    #[test]
    fn stock_goon_font_archive_is_published_by_alias_after_the_final_part() {
        let rows = records(include_bytes!("../../../tests/native/browser-resources/reverse/evidence/fonts/server.frames"));
        let mut cache = BrowserResources::new().unwrap();
        // The fixture's map DMI already occupies slot 0.
        cache.handle(14, &[0x1c, 0x8c, 0xc8, 0xba, ICON]).unwrap();
        for (side, kind, body) in &rows[..2] {
            assert_eq!(*side, b'S');
            cache.handle(*kind, body).unwrap();
        }
        let name = &rows[1].2[4..];
        let alias = std::str::from_utf8(name.strip_suffix(&[0]).unwrap()).unwrap();
        assert_eq!(cache.next_request().unwrap(), 1u32.to_le_bytes());
        assert!(cache.handle(159, &rows[2].2).unwrap().is_some());
        assert!(cache.open(alias).unwrap().is_none());
        assert!(cache.handle(159, &rows[3].2).unwrap().is_none());
        let mut file = cache.open(alias).unwrap().unwrap();
        let mut hash = Sha256::new();
        assert_eq!(io::copy(&mut file, &mut hash).unwrap(), 19_512);
        assert_eq!(format!("{:x}", hash.finalize()), "f4722d10b9e1b41eefe3b51a026312ee1970edb7782f94b0080d3d475945734c");
        assert!(cache.open("fa-regular-400.woff2").unwrap().is_none());
    }

    #[test]
    fn stock_runtime_png_alias_opens_only_the_sessions_rendered_image() {
        use super::super::resources::ResourceSession;
        let root = tempfile::tempdir().unwrap();
        let mut icons = ResourceSession::new(root.path(), "owner").unwrap();
        let mut cache = BrowserResources::new().unwrap();
        let source = crate::byond_resources::Resources::load(
            fixture().parent().unwrap(), vec!["equipment.dmi".into()], &root.path().join("no.rsc"), false,
        ).unwrap();
        icons.announce(&source.announcement()).unwrap();
        cache.handle(14, &source.announcement()).unwrap();
        let request = icons.request().unwrap().unwrap();
        let mut transfer = source.transfer(&request).unwrap();
        let mut step = icons.receive(&transfer.offer()).unwrap();
        while let TransferStep::Ack(ack) = step {
            step = icons.receive(&transfer.chunk(&ack).unwrap()).unwrap();
        }

        let frames = records(include_bytes!("../../../tests/native/browser-resources/reverse/evidence/previews/server.frames"));
        assert_eq!(frames.iter().map(|(side, k, _)| (*side,*k)).collect::<Vec<_>>(),
                   [(b'S',14),(b'S',254),(b'S',159),(b'S',159)]);
        let alias_body = &frames[1].2;
        let alias = std::str::from_utf8(&alias_body[4..alias_body.len()-1]).unwrap();
        cache.handle(14, &frames[0].2).unwrap();
        let (slots, _) = icons.announce_late(&frames[0].2).unwrap();
        assert_eq!(slots, [1]);
        cache.queue_media(1);
        assert_eq!(cache.next_request().unwrap(), 1u32.to_le_bytes());
        assert!(!cache.waiting_for_ui_files());
        cache.handle(254, alias_body).unwrap();
        assert!(cache.waiting_for_ui_files());
        assert!(cache.open(alias).unwrap().is_none());
        assert!(cache.handle(159, &frames[2].2).unwrap().is_some());
        assert!(cache.handle(159, &frames[3].2).unwrap().is_none());
        assert!(cache.open(alias).unwrap().is_none());
        let MediaDownload { kind, id, file, .. } = cache.take_media().unwrap();
        assert!(icons.install_live_icon(kind, id, file).unwrap());
        cache.publish_previews(icons.take_completed_previews(), &icons);
        assert!(!cache.waiting_for_ui_files());
        let mut bytes = Vec::new();
        cache.open(alias).unwrap().unwrap().read_to_end(&mut bytes).unwrap();
        let png = lodepng::decode32(&bytes).unwrap();
        assert_eq!((png.width, png.height), (32,32));
        assert!(png.buffer.iter().all(|&p| p == lodepng::RGBA::new(0xaa,0x50,0xc4,255)));
        // An alias assigned after installation shares the published PNG.
        cache.handle(254, &[&alias_body[..4], b"other.PNG\0"].concat()).unwrap();
        assert!(cache.open("other.PNG").unwrap().is_some());
        assert!(cache.next_request().is_none());
        assert!(BrowserResources::new().unwrap().open(alias).unwrap().is_none());
        assert!(cache.handle(254, &[&alias_body[..4], b"page.html\0"].concat()).is_err());
    }

    #[test]
    fn early_preview_aliases_resolve_after_reverse_order_ddmi_dependencies() -> Result<()> {
        use super::super::{resources::ResourceSession, NativeState};
        use std::io::Write;
        use std::sync::Mutex;

        let root = tempfile::tempdir()?;
        let files = Mutex::new(BrowserResources::new()?);
        let table = [1, 0, 0, 0, DYNAMIC_ICON, 2, 0, 0, 0, DYNAMIC_ICON, 3, 0, 0, 0, ICON];
        let mut icons = ResourceSession::new(root.path(), "viewer")?;
        icons.announce(&table)?;
        let mut state = NativeState { icons: Some(icons), ..NativeState::default() };
        let aliases = [(0u32, "previews/outer.png"), (1, "inner.png")];
        {
            let mut files = files.lock().unwrap();
            files.handle(14, &table)?;
            for (slot, alias) in aliases {
                files.handle(254, &[&slot.to_le_bytes(), alias.as_bytes(), b"\0"].concat())?;
                assert!(files.open(alias)?.is_none());
            }
        }

        let icons = state.icons.as_mut().unwrap();
        for (id, source) in [(1, 1u32), (2, 2)] {
            let mut recipe = NamedTempFile::new()?;
            recipe.write_all(b"DDMI\x08\0\0\0\x01")?;
            recipe.write_all(&source.to_le_bytes())?;
            recipe.write_all(&[8, 0x44, 0])?;
            assert!(!icons.install_live_icon(DYNAMIC_ICON, id, recipe)?);
        }
        assert!(!state.publish_completed_previews(&files));
        for (_, alias) in aliases {
            assert!(files.lock().unwrap().open(alias)?.is_none());
        }

        let mut source = NamedTempFile::new()?;
        source.write_all(include_bytes!("../../../tests/native/equipment.dmi"))?;
        assert!(state.icons.as_mut().unwrap().install_live_icon(ICON, 3, source)?);
        assert!(state.publish_completed_previews(&files));
        assert!(!state.publish_completed_previews(&files));

        let mut files = files.lock().unwrap();
        for (slot, alias) in aliases {
            let mut bytes = Vec::new();
            files.open(alias)?.unwrap().read_to_end(&mut bytes)?;
            let path = state.icons.as_ref().unwrap().local_path(slot).unwrap();
            assert_eq!(bytes, std::fs::read(path)?);
        }
        assert!(files.next_request().is_none());
        assert!(!files.waiting_for_ui_files());
        Ok(())
    }

    fn replay() -> BrowserResources {
        let mut cache = BrowserResources::new().unwrap();
        let mut replies = VecDeque::new();
        let mut alias = String::new();
        for (direction, kind, data) in trace() {
            if direction == b'C' {
                assert_eq!(replies.pop_front(), Some((kind, data)));
                continue;
            }
            assert_eq!(direction, b'S');
            if kind == 254 {
                alias = std::str::from_utf8(&data[4..data.len() - 1])
                    .unwrap()
                    .to_owned();
            }
            if let Some(ack) = cache.handle(kind, &data).unwrap() {
                replies.push_back((159, ack.to_vec()));
            }
            if let Some(request) = cache.next_request() {
                replies.push_back((60, request.to_vec()));
            }
            if !cache.ready() {
                assert!(cache.open(&alias).unwrap().is_none());
            }
        }
        assert!(replies.is_empty() && cache.ready());
        cache
    }

    #[test]
    fn stock_requests_acks_aliases_and_installed_digests_match() {
        let cache = replay();
        let rows: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(fixture().join("report.json")).unwrap()).unwrap();
        assert_eq!(rows.len(), 6);
        for row in rows {
            let alias = row["alias"].as_str().unwrap();
            let mut f = cache.open(alias).unwrap().unwrap();
            let mut hash = Sha256::new();
            let len = io::copy(&mut f, &mut hash).unwrap();
            assert_eq!(Some(len), row["bytes"].as_u64());
            assert_eq!(
                format!("{:x}", hash.finalize()),
                row["sha256"].as_str().unwrap()
            );
            assert!(cache
                .open(alias.strip_prefix("fixture-").unwrap())
                .unwrap()
                .is_none());
        }
    }

    #[test]
    fn alias_replacement_hides_old_bytes_and_reuses_completed_ids() {
        let rows = trace();
        let first_alias = rows.iter().find(|(_, k, _)| *k == 254).unwrap().2.clone();
        let name = std::str::from_utf8(&first_alias[4..first_alias.len() - 1]).unwrap();
        let mut cache = replay();
        let mut held = cache.open(name).unwrap().unwrap();
        let mut second = 0u32.to_le_bytes().to_vec();
        second.extend(b"second-name.js\0");
        cache.handle(254, &second).unwrap();
        assert!(cache.open("second-name.js").unwrap().is_some());
        assert!(cache.next_request().is_none());
        cache.handle(14, &[31, 32, 33, 34, 0]).unwrap();
        let mut rebound = first_alias.clone();
        rebound[..4].copy_from_slice(&6u32.to_le_bytes());
        cache.handle(254, &rebound).unwrap();
        assert!(cache.open(name).unwrap().is_none());
        assert!(!cache.ready());
        assert_eq!(cache.next_request(), Some(6u32.to_le_bytes()));
        let other = BrowserResources::new().unwrap();
        assert!(other.open("second-name.js").unwrap().is_none());
        drop(cache);
        let mut bytes = Vec::new();
        held.read_to_end(&mut bytes).unwrap();
        assert_eq!(
            bytes,
            include_bytes!("../../../tests/native/browser-resources/script.js")
        );
    }

    #[test]
    #[ignore = "requires local Chromium, Node and client/node_modules"]
    fn chromium_loads_stock_html_js_css_and_png() {
        use crate::net::{spawn_http, CacheFiles};
        let cache = replay();
        let scope = format!("{}/", uuid::Uuid::new_v4());
        let prefix = scope.clone();
        let files = CacheFiles::Gateway(Box::new(move |path| match path.strip_prefix(&prefix) {
            Some(alias) => cache.open(alias).map(|f| f.map(crate::net::CacheEntry::File)),
            None => Ok(None),
        }));
        let root = tempfile::tempdir().unwrap();
        let address = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let (events, _rx) = std::sync::mpsc::channel();
        spawn_http(
            address,
            root.path().into(),
            root.path().into(),
            files,
            "{}".into(),
            Default::default(),
            events,
            Default::default(),
            false,
            None, None,
        )
        .unwrap();
        let status = std::process::Command::new("node")
            .arg(fixture().join("browser.mjs"))
            .arg(format!("http://{address}/cache/{scope}"))
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn late_icon_slots_and_browser_aliases_share_one_transfer_channel() {
        use super::super::resources::{ResourceSession, ICON};
        let root = tempfile::tempdir().unwrap();
        let mut icons = ResourceSession::new(root.path(), "viewer").unwrap();
        let mut files = BrowserResources::new().unwrap();
        let preload = [1, 0, 0, 0, 0];
        files.handle(14, &preload).unwrap();
        icons.announce(&preload).unwrap();
        assert!(icons.request().unwrap().is_none());

        let dmi = include_bytes!("../../../tests/native/equipment.dmi");
        let id = crate::byond_resources::update_content_id(u32::MAX, dmi);
        let mut row = id.to_le_bytes().to_vec();
        row.push(ICON);
        let table = [row.as_slice(), &[9, 0, 0, 0, 0], &row].concat();
        files.handle(14, &table).unwrap();
        let (slots, reused) = icons.announce_late(&table).unwrap();
        assert!(!reused);
        for slot in slots { files.queue_media(slot); }
        assert_eq!(files.next_request().unwrap(), 1u32.to_le_bytes());
        assert!(!files.waiting_for_ui_files());
        files.handle(254, &[2, 0, 0, 0, b'a', b'.', b'j', b's', 0]).unwrap();
        assert!(files.waiting_for_ui_files());
        assert!(files.next_request().is_none());

        let mut offer = [id, u32::MAX, 0, 2].into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>();
        offer.push(1);
        offer.extend((dmi.len() as u32).to_le_bytes());
        offer.push(ICON);
        offer.extend(b"held.dmi\0##action=load_rsc\0\0");
        assert!(files.handle(159, &offer).unwrap().is_some());
        assert!(icons.icon_path(1).is_none());
        let mut part = [id, u32::MAX, 1, 2, 0].into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>();
        part.extend(dmi);
        assert!(files.handle(159, &part).unwrap().is_none());
        let MediaDownload { kind, id: received, file, .. } = files.take_media().unwrap();
        assert!(icons.install_live_icon(kind, received, file).unwrap());
        assert!(icons.is_icon_slot(3));
        assert_eq!(icons.icon_path(1), icons.icon_path(3));
        assert_eq!(std::fs::read(root.path().join(icons.icon_path(3).unwrap())).unwrap(), dmi);
        assert!(files.open("held.dmi").unwrap().is_none());
        assert_eq!(files.next_request().unwrap(), 2u32.to_le_bytes());
        assert_eq!(icons.announce_late(&row).unwrap(), (Vec::new(), true));
        assert_eq!(icons.icon_path(4), icons.icon_path(1));
    }

    #[test]
    fn stock_dynamic_hand_transfers_render_the_requested_slot() {
        use super::super::resources::ResourceSession;
        let root = tempfile::tempdir().unwrap();
        let mut icons = ResourceSession::new(root.path(), "viewer").unwrap();
        let mut files = BrowserResources::new().unwrap();

        // The stock fixture's DMF occupies slot zero. Use the same DMI bytes
        // as the stock preload, exercising its regular bulk installation.
        let equipment = fixture().parent().unwrap().to_owned();
        let source = crate::byond_resources::Resources::load(
            &equipment, vec!["equipment.dmi".to_owned()], &root.path().join("no.rsc"), false,
        ).unwrap();
        let mut table = vec![0x20, 0xf1, 0x56, 0xcc, 0];
        table.extend(source.announcement());
        files.handle(14, &table).unwrap();
        icons.announce(&table).unwrap();
        assert_eq!(icons.request().unwrap().unwrap(), 1u32.to_le_bytes());
        let mut bulk = source.transfer(&0u32.to_le_bytes()).unwrap();
        let mut step = icons.receive(&bulk.offer()).unwrap();
        while let TransferStep::Ack(ack) = step {
            step = icons.receive(&bulk.chunk(&ack).unwrap()).unwrap();
        }
        assert!(icons.icon_path(1).is_some());

        let frames: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../tests/native/dynamic-icon/wire/type159.json",
        )).unwrap();
        assert_eq!(frames.len(), 4);
        for (stage, pair) in frames.chunks_exact(2).enumerate() {
            let slot = stage as u32 + 2;
            let decode = |frame: &serde_json::Value| {
                assert_eq!(frame["slot"], slot);
                let hex = frame["body"].as_str().unwrap();
                (0..hex.len()).step_by(2)
                    .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect::<Vec<_>>()
            };
            let offer = decode(&pair[0]);
            let chunk = decode(&pair[1]);
            let mut row = offer[..4].to_vec();
            row.push(DYNAMIC_ICON);
            files.handle(14, &row).unwrap();
            let (downloads, reused) = icons.announce_late(&row).unwrap();
            assert!(!reused);
            assert_eq!(downloads, [slot]);
            files.queue_media(slot);
            assert_eq!(files.next_request().unwrap(), slot.to_le_bytes());
            assert!(!files.waiting_for_ui_files());
            assert!(files.handle(159, &offer).unwrap().is_some());
            assert!(files.handle(159, &chunk).unwrap().is_none());
            let MediaDownload { kind, id, file, .. } = files.take_media().unwrap();
            assert!(icons.install_live_icon(kind, id, file).unwrap());
            let png = std::fs::read(root.path().join(icons.icon_path(slot).unwrap())).unwrap();
            let image = lodepng::decode32(&png).unwrap();
            assert_eq!((image.width, image.height), (32, 32));
            let color = [0xc23413, 0x2a4ada][stage];
            for (i, pixel) in image.buffer.iter().enumerate() {
                let expected = if (20..28).contains(&(i % 32)) && (13..22).contains(&(i / 32)) {
                    lodepng::RGBA::new((color >> 16) as u8, (color >> 8) as u8, color as u8, 255)
                } else {
                    lodepng::RGBA::new(0, 0, 0, 0)
                };
                assert_eq!(*pixel, expected, "stage {} pixel {i}", stage + 1);
            }
        }
        assert_ne!(icons.icon_path(2), icons.icon_path(3));
    }

    #[test]
    fn direct_file_must_match_announced_content_id() {
        let mut cache = BrowserResources::new().unwrap();
        for (d, k, mut data) in trace() {
            if d != b'S' {
                continue;
            }
            if k == 159 && word(&data, 8).unwrap() > 0 {
                *data.last_mut().unwrap() ^= 1;
                assert!(cache.handle(k, &data).is_err());
                assert!(!cache.ready() && cache.open("fixture-script.js").unwrap().is_none());
                return;
            }
            cache.handle(k, &data).unwrap();
            cache.next_request();
        }
        panic!("no direct file");
    }

    #[test]
    fn valid_gzip_cannot_hide_wrong_record_length_id_or_contents() {
        use flate2::{write::GzEncoder, Compression};
        let frames = trace();
        let start = frames
            .iter()
            .position(|(_, k, b)| *k == 254 && b[4..] == *b"fixture-bundle.js\0")
            .unwrap();
        let mut offer = frames[start + 2].2.clone();
        let chunk = &frames[start + 4].2;
        let mut raw = Vec::new();
        GzDecoder::new(&chunk[20..]).read_to_end(&mut raw).unwrap();

        for offset in [0, 6, 18, raw.len() - 1] {
            let mut cache = BrowserResources::new().unwrap();
            // Preserve original slot numbers and their full table including earlier types.
            for (d, k, b) in &frames[..start] {
                if *d == b'S' && *k == 14 {
                    cache.handle(*k, b).unwrap();
                }
            }
            cache.handle(254, &frames[start].2).unwrap();
            assert_eq!(cache.next_request().unwrap(), frames[start].2[..4]);
            let mut changed = raw.clone();
            changed[offset] ^= 1;
            let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
            gzip.write_all(&changed).unwrap();
            let packed = gzip.finish().unwrap();
            let size_pos = offer.len() - 4;
            offer[size_pos..].copy_from_slice(&(packed.len() as u32).to_le_bytes());
            assert!(cache.handle(159, &offer).unwrap().is_some());
            let mut corrupted_chunk = chunk[..20].to_vec();
            corrupted_chunk.extend(packed);
            assert!(cache.handle(159, &corrupted_chunk).is_err());
            assert!(cache.open("fixture-bundle.js").unwrap().is_none() && !cache.ready());
        }
    }

    #[test]
    fn truncated_wrong_or_corrupt_transfers_never_publish() {
        let frames = trace();
        for corruption in 0..6 {
            let mut cache = BrowserResources::new().unwrap();
            let mut checked = false;
            let mut alias = String::new();
            for (d, k, mut b) in frames.clone() {
                if d == b'C' {
                    continue;
                }
                if k == 254 {
                    alias = String::from_utf8(b[4..b.len() - 1].to_owned()).unwrap();
                }
                if k == 159 && alias == "fixture-atlas.png" {
                    let i = word(&b, 8).unwrap();
                    if (corruption == 0 && i == 0)
                        || (corruption == 1 && i == 1)
                        || (corruption >= 2 && i == 2)
                    {
                        match corruption {
                            0 => b[17..21].copy_from_slice(&u32::MAX.to_le_bytes()),
                            1 => b[8] = 2,
                            2 => b[0] ^= 1,
                            3 => b[16] ^= 1,
                            4 => {
                                b.pop();
                            }
                            5 => {
                                let crc = b.len() - 8;
                                b[crc] ^= 1;
                            }
                            _ => unreachable!(),
                        }
                        assert!(cache.handle(k, &b).is_err());
                        assert!(!cache.ready() && cache.open(&alias).unwrap().is_none());
                        assert!(cache.next_request().is_none());
                        checked = true;
                        break;
                    }
                }
                cache.handle(k, &b).unwrap();
                cache.next_request();
            }
            assert!(checked);
        }
    }

    #[test]
    fn refuses_invalid_or_unannounced_aliases() {
        for name in [
            b"../script.js\0".as_slice(),
            b"/abs\0",
            b"a\\b\0",
            b"x\0y\0",
            b"missing-nul",
            b"%2e%2e/asset\0",
        ] {
            let mut cache = BrowserResources::new().unwrap();
            cache.handle(14, &[7, 8, 9, 10, 0]).unwrap();
            assert!(cache.handle(254, &[&[0; 4], name].concat()).is_err());
            assert!(!cache.ready());
        }
        let mut cache = BrowserResources::new().unwrap();
        assert!(cache.handle(254, b"\0\0\0\0asset.js\0").is_err());
    }

    #[test]
    fn accepts_jpg_and_ttf_otf_browse_rsc_kinds() {
        let mut cache = BrowserResources::new().unwrap();
        let jpg_bytes = b"\xff\xd8\xff\xe0";
        let jpg_id = crate::byond_resources::update_content_id(u32::MAX, jpg_bytes);
        let ttf_id = 0x55667788u32;
        let mut announce = Vec::new();
        announce.extend(jpg_id.to_le_bytes());
        announce.push(11);
        announce.extend(ttf_id.to_le_bytes());
        announce.push(14);
        cache.handle(14, &announce).unwrap();
        cache.handle(254, b"\0\0\0\0photo.jpg\0").unwrap();
        cache.handle(254, b"\x01\0\0\0ui.ttf\0").unwrap();
        assert_eq!(cache.next_request().unwrap(), 0u32.to_le_bytes());
        let mut offer = Vec::new();
        offer.extend(jpg_id.to_le_bytes());
        offer.extend(u32::MAX.to_le_bytes());
        offer.extend(0u32.to_le_bytes());
        offer.extend(2u32.to_le_bytes());
        offer.push(1);
        offer.extend((jpg_bytes.len() as u32).to_le_bytes());
        offer.push(11);
        offer.extend(b"photo.jpg\0##action=load_rsc\0\0");
        assert!(cache.handle(159, &offer).unwrap().is_some());
        let mut data = Vec::new();
        data.extend(jpg_id.to_le_bytes());
        data.extend(u32::MAX.to_le_bytes());
        data.extend(1u32.to_le_bytes());
        data.extend(2u32.to_le_bytes());
        data.extend(0u32.to_le_bytes());
        data.extend(jpg_bytes);
        assert!(cache.handle(159, &data).unwrap().is_none());
        let mut loaded = Vec::new();
        cache.open("photo.jpg").unwrap().unwrap().read_to_end(&mut loaded).unwrap();
        assert_eq!(loaded, jpg_bytes);
        assert_eq!(cache.next_request().unwrap(), 1u32.to_le_bytes());
    }
}
