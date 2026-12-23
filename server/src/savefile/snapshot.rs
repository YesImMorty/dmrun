//! Lossless DMRun snapshots of stock saves. ExportText is an observation, not
//! a serialization: it omits location IDs, unused bytes and some value tags.
//! Keep the entire immutable stock file. The optional overlay describes the
//! current ordered tree, retaining each original buffer or replacing it, then
//! appending only values constructed by DMRun. Never rewrite BYOND records.
use super::binary::Cursor;
use super::*;
use sha2::{Digest, Sha256};
use std::io;

pub(super) const MAGIC: &[u8] = b"DMRUN-SAVE-516\x00\x01";
const SIDE: &[u8] = b"DMRUN-SIDE-516\x00\x01";
const SUFFIX: &str = ".dmrun-sidecar";
type Hash = [u8; 32];

pub(super) fn is_snapshot(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC) || bytes.starts_with(SIDE)
}

pub(super) fn is_sidecar(bytes: &[u8]) -> bool {
    bytes.starts_with(SIDE)
}

fn companion(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(SUFFIX);
    name.into()
}

pub(super) fn require_unpaired(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(companion(path)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(io::Error::other("sidecar appeared after open, refusing unpaired savefile write")),
    }
}

/// A handle opened on a new or text save must not implicitly convert a
/// restored binary, snapshot or pair into a text file on its next flush.
pub(super) fn check_text_target(path: &Path) -> io::Result<()> {
    use std::io::Read;
    require_unpaired(path)?;
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
        Ok(m) if !m.is_file() => return Err(io::Error::other("expected a regular savefile")),
        Ok(m) if m.len() == 0 => return Ok(()),
        _ => {}
    }
    let mut header = [0u8; MARKER.len()];
    std::fs::File::open(path)?.read_exact(&mut header)?;
    if header != MARKER.as_bytes() {
        return Err(io::Error::other("refusing to replace a non-text savefile with stale text"));
    }
    Ok(())
}

fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if !m.is_file() => Err(io::Error::other("expected a regular savefile")),
        Ok(_) => crate::net::CachedFile::from(path.to_path_buf())
            .read_vec(MAX_SAVE_BYTES)
            .map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn lock_generation(path: &Path) -> io::Result<std::fs::File> {
    #[cfg(not(windows))]
    let file = crate::net::open_regular(path)?
        .ok_or_else(|| io::Error::other("expected regular savefile for lock"))?.0;
    // Windows enforces exclusive byte-range locks even against other handles
    // in this process. Lock a stable sibling so verification can reopen the
    // payload and atomic replacement does not change the lock's identity.
    #[cfg(windows)]
    let file = {
        let mut name = path.as_os_str().to_owned();
        name.push(".dmrun-lock");
        let name = PathBuf::from(name);
        if name.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err(io::Error::other("expected regular savefile lock"));
        }
        std::fs::File::options().read(true).write(true).create(true).truncate(false).open(name)?
    };
    file.try_lock().map_err(|e| io::Error::other(format!("savefile busy: {e}")))?;
    Ok(file)
}

pub(super) struct Guard {
    // For sidecars the original is also re-checked before each replacement.
    source: Option<Hash>,
    expected: Mutex<Option<Hash>>,
}

impl Guard {
    pub(super) fn commit(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        // Reconstruct on the worker before publishing, keeping the expensive
        // binary decode and dangling-reference checks off the tick thread.
        let marker = if self.source.is_some() { SIDE } else { MAGIC };
        let body = checked_body(bytes, marker).map_err(io::Error::other)?;
        decode_body(body).map_err(io::Error::other)?;
        let mut expected = self.expected.lock().unwrap();
        // Serialize cooperating writers. Re-open by name *after* acquiring the
        // lock since another process may already have replaced the old inode.
        let _file = lock_generation(path)?;
        let target = if let Some(source) = self.source {
            if read(path)?.map(|b| Hash::from(Sha256::digest(b))) != Some(source) {
                return Err(io::Error::other(
                    "original binary savefile changed; refusing sidecar write",
                ));
            }
            companion(path)
        } else {
            require_unpaired(path)?;
            path.to_path_buf()
        };
        let current = read(&target)?.map(|b| Hash::from(Sha256::digest(b)));
        if current != *expected {
            return Err(io::Error::other(format!(
                "savefile changed externally: {}",
                target.display()
            )));
        }
        let result = crate::persistence::replace(&target, bytes);
        // Directory fsync can fail after the rename. Keep the failure visible
        // but let the next explicit Flush retry our own published generation.
        if result.is_ok() || read(&target).is_ok_and(|b| b.as_deref() == Some(bytes)) {
            *expected = Some(Sha256::digest(bytes).into());
        }
        result
    }
}

pub(super) struct Snapshot {
    original: Vec<u8>,
    pub(super) guard: Arc<Guard>,
}

impl Snapshot {
    pub(super) fn is_paired(&self) -> bool {
        self.guard.source.is_some()
    }

    fn new(original: &[u8], side: bool, previous: Option<&[u8]>) -> Self {
        Self {
            original: original.to_vec(),
            guard: Arc::new(Guard {
                source: side.then(|| Sha256::digest(original).into()),
                expected: Mutex::new(previous.map(|b| Sha256::digest(b).into())),
            }),
        }
    }

    pub(super) fn encode(&self, root: &Node) -> Result<Vec<u8>, String> {
        let mut bytes = if self.guard.source.is_some() { SIDE } else { MAGIC }.to_vec();
        let mut body = Vec::new();
        put_bytes(&mut body, &self.original)?;
        write_node(&mut body, root, 0)?;
        if bytes.len() + 32 + body.len() > MAX_SAVE_BYTES {
            return Err("snapshot exceeds savefile size limit".into());
        }
        bytes.extend_from_slice(&Sha256::digest(&body));
        bytes.extend_from_slice(&body);
        Ok(bytes)
    }
}

pub(super) fn load_disk(data: &mut Data, bytes: &[u8], path: &Path, enabled: bool) -> Result<(), String> {
    // The setting permits writes. Omitting it after a restart must never
    // select the older stock generation or hide a damaged companion.
    if let Some(side) = read(&companion(path)).map_err(|e| format!("cannot read sidecar: {e}"))? {
        load(data, &side, Some(bytes))?;
        if !enabled {
            data.read_only_binary = true;
            data.disk = None;
            data.snapshot = None;
            eprintln!("[savefile] verified sidecar for {} opened read-only, DMRUN_BINARY_SAVEFILE_SIDECARS=1 required for writes", path.display());
        }
        return Ok(());
    }
    if enabled && !bytes.is_empty() && !bytes.starts_with(MARKER.as_bytes()) && !is_snapshot(bytes) {
        let (root, version) = binary::decode(bytes)?;
        data.binary_version = Some(version);
        data.root = root;
        data.snapshot = Some(Snapshot::new(bytes, true, None));
        return Ok(());
    }
    data.load(bytes)
}

pub(super) fn load(data: &mut Data, bytes: &[u8], source: Option<&[u8]>) -> Result<(), String> {
    let magic = if source.is_some() { SIDE } else { MAGIC };
    let (original, root, version) = decode_body(checked_body(bytes, magic)?)?;
    if source.is_some_and(|s| s != original) {
        return Err("original binary savefile changed; refusing stale sidecar".into());
    }
    data.root = root;
    data.binary_version = Some(version);
    data.snapshot = Some(Snapshot::new(original, source.is_some(), Some(bytes)));
    Ok(())
}

fn checked_body<'a>(bytes: &'a [u8], magic: &[u8]) -> Result<&'a [u8], String> {
    let mut input = Cursor::new(
        bytes
            .strip_prefix(magic)
            .ok_or("invalid DMRun savefile or sidecar version")?,
    );
    let digest = input.take(32)?;
    let body = &bytes[magic.len() + 32..];
    if &Sha256::digest(body)[..] != digest {
        return Err("DMRun snapshot SHA-256 mismatch".into());
    }
    Ok(body)
}

fn decode_body(body: &[u8]) -> Result<(&[u8], Node, (u16, u16)), String> {
    let mut input = Cursor::new(body);
    let original = get_bytes(&mut input)?;
    let (mut root, version) = binary::decode(original)?;
    if !input.done() {
        let mut budget = Budget {
            nodes: MAX_NODES,
            values: MAX_VALUES,
        };
        read_node(&mut input, &mut root, 0, &mut budget)?;
        if !input.done() {
            return Err("trailing data in DMRun snapshot".into());
        }
    }
    // The initial migration has no overlay yet. A missing object directory
    // there would otherwise be noticed only on the player's first write.
    let mut left = MAX_VALUES;
    validate(&root, &root, &mut Vec::new(), &mut left)?;
    Ok((original, root, version))
}

fn put_len(out: &mut Vec<u8>, len: usize) -> Result<(), String> {
    let n = u32::try_from(len).map_err(|_| "snapshot field too large")?;
    out.extend_from_slice(&n.to_le_bytes());
    Ok(())
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), String> {
    put_len(out, bytes.len())?;
    out.extend_from_slice(bytes);
    Ok(())
}

fn get_bytes<'a>(input: &mut Cursor<'a>) -> Result<&'a [u8], String> {
    let len = input.word()? as usize;
    input.take(len)
}

fn string(input: &mut Cursor<'_>) -> Result<String, String> {
    std::str::from_utf8(get_bytes(input)?)
        .map(str::to_owned)
        .map_err(|e| e.to_string())
}

fn write_node(out: &mut Vec<u8>, node: &Node, depth: usize) -> Result<(), String> {
    if depth > MAX_NESTING {
        return Err("snapshot directory depth limit exceeded".into());
    }
    if out.len() > MAX_SAVE_BYTES {
        return Err("snapshot too large".into());
    }
    out.push(u8::from(node.keep) | (u8::from(node.stock_prefix != 0) << 1));
    let extra = node.buf.get(node.stock_prefix..).ok_or("invalid stock buffer prefix")?;
    put_len(out, extra.len())?;
    for value in extra {
        write_value(out, value, 0)?;
    }
    put_len(out, node.kids.len())?;
    for (name, kid) in &node.kids {
        put_bytes(out, name.as_bytes())?;
        write_node(out, kid, depth + 1)?;
    }
    Ok(())
}

fn write_value(out: &mut Vec<u8>, value: &SVal, depth: usize) -> Result<(), String> {
    if depth > MAX_NESTING {
        return Err("snapshot nesting limit exceeded".into());
    }
    if out.len() > MAX_SAVE_BYTES {
        return Err("snapshot too large".into());
    }
    match value {
        SVal::Null => out.push(0),
        SVal::Num(n) => {
            out.push(1);
            out.extend_from_slice(&n.to_le_bytes());
        }
        SVal::Text(s) | SVal::Path(s) | SVal::Obj(s) => {
            out.push(match value {
                SVal::Text(_) => 2,
                SVal::Path(_) => 3,
                _ => 4,
            });
            put_bytes(out, s.as_bytes())?;
        }
        SVal::File { name, data, kind } => {
            out.push(5);
            out.push(*kind);
            put_bytes(out, name.as_bytes())?;
            put_bytes(out, data)?;
        }
        SVal::List(items) | SVal::Alist(items) => {
            out.push(if matches!(value, SVal::List(_)) { 6 } else { 7 });
            put_len(out, items.len())?;
            for (key, val) in items {
                write_value(out, key, depth + 1)?;
                out.push(u8::from(val.is_some()));
                if let Some(val) = val {
                    write_value(out, val, depth + 1)?;
                }
            }
        }
        SVal::Matrix(m) => {
            out.push(8);
            put_numbers(out, m);
        }
        SVal::Vector(v, n) => {
            out.push(if *n == 2 { 9 } else { 10 });
            put_numbers(out, &v[..*n]);
        }
        SVal::Pixloc(x, y, z) => {
            out.push(11);
            put_numbers(out, &[*x, *y]);
            out.extend_from_slice(&z.to_le_bytes());
        }
        _ => return Err("unsupported new value in DMRun snapshot".into()),
    }
    Ok(())
}

fn put_numbers(out: &mut Vec<u8>, numbers: &[f32]) {
    for n in numbers {
        out.extend_from_slice(&n.to_le_bytes());
    }
}

struct Budget {
    nodes: usize,
    values: usize,
}

fn read_node(input: &mut Cursor<'_>, node: &mut Node, depth: usize, budget: &mut Budget) -> Result<(), String> {
    if depth > MAX_NESTING {
        return Err("snapshot directory depth limit exceeded".into());
    }
    budget.nodes = budget.nodes.checked_sub(1).ok_or("snapshot node limit exceeded")?;
    let flags = input.byte()?;
    if flags > 3 {
        return Err("invalid snapshot flags".into());
    }
    node.keep = flags & 1 != 0;
    if flags & 2 == 0 {
        node.clear_buffer();
    } else if node.stock_prefix == 0 {
        return Err("missing stock buffer".into());
    }
    for _ in 0..input.word()? {
        node.buf.push(read_value(input, 0, budget)?);
    }
    let mut old: HashMap<String, Node> = std::mem::take(&mut node.kids).into_iter().collect();
    let mut seen = HashSet::default();
    for _ in 0..input.word()? {
        let name = string(input)?;
        if !seen.insert(name.clone()) {
            return Err("duplicate snapshot directory".into());
        }
        let mut child = old.remove(&name).unwrap_or_default();
        read_node(input, &mut child, depth + 1, budget)?;
        node.kids.push((name, child));
    }
    Ok(())
}

fn read_value(input: &mut Cursor<'_>, depth: usize, budget: &mut Budget) -> Result<SVal, String> {
    if depth > MAX_NESTING {
        return Err("snapshot nesting limit exceeded".into());
    }
    budget.values = budget.values.checked_sub(1).ok_or("snapshot value limit exceeded")?;
    let tag = input.byte()?;
    Ok(match tag {
        0 => SVal::Null,
        1 => SVal::Num(input.number()?),
        2 => SVal::Text(string(input)?),
        3 => SVal::Path(string(input)?),
        4 => SVal::Obj(string(input)?),
        5 => SVal::File {
            kind: input.byte()?,
            name: string(input)?,
            data: get_bytes(input)?.to_vec(),
        },
        6 | 7 => {
            let mut items = Vec::new();
            for _ in 0..input.word()? {
                let key = read_value(input, depth + 1, budget)?;
                let val = match input.byte()? {
                    0 => None,
                    1 => Some(read_value(input, depth + 1, budget)?),
                    _ => return Err("invalid snapshot association flag".into()),
                };
                items.push((key, val));
            }
            if tag == 6 {
                SVal::List(items)
            } else {
                SVal::Alist(items)
            }
        }
        8 => {
            let mut m = [0.; 6];
            for v in &mut m {
                *v = input.number()?;
            }
            SVal::Matrix(m)
        }
        9 | 10 => {
            let n = usize::from(tag) - 7;
            let mut v = [0.; 3];
            for coord in &mut v[..n] {
                *coord = input.number()?;
            }
            SVal::Vector(v, n)
        }
        11 => SVal::Pixloc(input.number()?, input.number()?, input.word()? as i32),
        _ => return Err(format!("unsupported snapshot value tag {tag}")),
    })
}

// Recheck location references after applying deletions/replacements. Resolving
// an offset never follows its value, so a cyclic list is still legal.
fn validate(root: &Node, node: &Node, at: &mut Vec<String>, left: &mut usize) -> Result<(), String> {
    fn check(root: &Node, at: &[String], v: &SVal, left: &mut usize) -> Result<(), String> {
        let v = if let SVal::Located(_, value) = v {
            value.as_ref()
        } else {
            v
        };
        *left = left.checked_sub(1).ok_or("snapshot value limit exceeded")?;
        match v {
            SVal::Obj(rel) => {
                let ty = root.at(&resolve(at, rel)).and_then(|n| n.child("type"))
                    .and_then(|n| n.buf.first());
                if !matches!(ty, Some(SVal::Path(_))) {
                    return Err("snapshot edit would leave a dangling object directory".into());
                }
            }
            SVal::Reference(rel, offset) => {
                if !root
                    .at(&resolve(at, rel))
                    .is_some_and(|n| n.locations.contains_key(offset))
                {
                    return Err("snapshot edit would leave a dangling stock reference".into());
                }
            }
            SVal::List(items) | SVal::Alist(items) => {
                for (k, value) in items {
                    check(root, at, k, left)?;
                    if let Some(v) = value {
                        check(root, at, v, left)?;
                    }
                }
            }
            SVal::LegacyAppearance(slots) => {
                for v in slots.iter().flatten() {
                    check(root, at, v, left)?;
                }
            }
            SVal::Appearance(base, fields) => {
                check(root, at, base, left)?;
                for (_, v) in fields {
                    check(root, at, v, left)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    for v in &node.buf {
        check(root, at, v, left)?;
    }
    for (name, child) in &node.kids {
        at.push(name.clone());
        validate(root, child, at, left)?;
        at.pop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STOCK: &[u8] = include_bytes!("../../../tests/savefile/stock-516.1689.sav");
    const EXPECTED: &[u8] = include_bytes!("../../../tests/savefile/stock-516.1689.export");

    fn wrap(body: &[u8]) -> Vec<u8> {
        [MAGIC, &Sha256::digest(body)[..], body].concat()
    }

    fn initial() -> Vec<u8> {
        let mut body = Vec::new();
        put_bytes(&mut body, STOCK).unwrap();
        wrap(&body)
    }

    fn disk(path: &Path, enabled: bool) -> Result<Data, String> {
        let mut data = Data {
            disk: Some(path.into()),
            ..Default::default()
        };
        load_disk(&mut data, &std::fs::read(path).unwrap(), path, enabled)?;
        Ok(data)
    }

    fn assert_stock(data: &Data) {
        assert_eq!(export_bytes(&data.root, false), EXPECTED);
        assert_eq!(data.binary_version, Some((514, 0)));
        assert_eq!(
            data.root.child("proper").unwrap().buf,
            [SVal::ByteText(b"\xff\x15house".to_vec())]
        );
        let objects = data.root.child("objects").unwrap();
        let shared = objects.child(".0").unwrap().child("shared").unwrap();
        assert_eq!(shared.buf, [SVal::Reference("../..".into(), 84)]);
        assert!(matches!(objects.locations[&84].as_ref(), SVal::List(_)));
    }

    #[test]
    fn stock_snapshot_roundtrip_survives_edits_and_preserves_locations() {
        for side in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("stock.sav");
            let target = if side { companion(&path) } else { path.clone() };
            let start = if side { STOCK.to_vec() } else { initial() };
            std::fs::write(&path, &start).unwrap();
            let mut d = disk(&path, side).unwrap();
            assert_stock(&d);
            assert!(!d.read_only_binary);
            let extra = vec![
                SVal::Text("中文\n\0\\\"".into()),
                SVal::Num(-0.0),
                SVal::Obj("/objects/.0".into()),
                SVal::Path("/datum".into()),
                SVal::File {
                    name: "a;=b".into(),
                    data: (0..=255).collect(),
                    kind: 3,
                },
                SVal::Alist(vec![(SVal::Null, Some(SVal::List(vec![(SVal::Num(7.), None)])))]),
                SVal::Matrix([1.5, 2., -3., 4., 5., 6.]),
                SVal::Vector([1., 2., 0.], 2),
                SVal::List(vec![(SVal::Vector([1., 2., 3.], 3), None)]),
                SVal::Pixloc(33.5, 64., 2),
            ];
            d.root.child_mut("sp ace").child_mut("test=key").clear_buffer();
            d.root.child_mut("stream").buf.extend(extra.clone());
            d.root.kids.retain(|(name, _)| name != "moved");
            d.root.child_mut("new = key").buf = extra.clone();
            let expected = export_bytes(&d.root, false);
            let io = AsyncIo::spawn();
            d.persist(&path, Some(&io), false).unwrap();
            io.flush_all_durable().unwrap();
            let mut again = disk(&path, side).unwrap();
            assert_eq!(export_bytes(&again.root, false), expected);
            assert_eq!(again.root.child("new = key").unwrap().buf, extra);
            assert_eq!(again.root.child("sp ace").unwrap().child("test=key").unwrap().buf, []);
            assert!(again.root.child("moved").is_none());
            assert_eq!(again.snapshot.as_ref().unwrap().original, STOCK);
            again.root.child_mut("new = key").clear_buffer();
            again.persist(&path, None, true).unwrap();
            assert!(disk(&path, side)
                .unwrap()
                .root
                .child("new = key")
                .unwrap()
                .buf
                .is_empty());
            assert!(std::fs::read(target).unwrap().windows(STOCK.len()).any(|w| w == STOCK));
            if side {
                assert_eq!(std::fs::read(&path).unwrap(), STOCK);
                let readonly = disk(&path, false).unwrap();
                assert!(readonly.read_only_binary && readonly.disk.is_none());
                assert_eq!(export_bytes(&readonly.root, false), export_bytes(&again.root, false));
                assert!(readonly.persist(&path, None, true).is_err());
            }
        }
    }

    #[test]
    fn an_open_writer_cannot_convert_a_restored_generation_to_text_or_shadow_a_pair() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input.sav");
        let stale = Data::default();
        for original in [STOCK.to_vec(), initial()] {
            std::fs::write(&path, &original).unwrap();
            assert!(stale.persist(&path, None, true).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
        let standalone = disk(&path, false).unwrap();
        std::fs::write(companion(&path), b"late companion").unwrap();
        assert!(standalone.persist(&path, None, true).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), initial());
        std::fs::remove_file(&path).unwrap();
        assert!(stale.persist(&path, None, true).is_err());
        assert!(!path.exists());
        assert_eq!(std::fs::read(companion(&path)).unwrap(), b"late companion");
    }

    #[test]
    fn busy_snapshot_lock_defers_flush_without_publishing_or_losing_the_retry() {
        for side in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("input.sav");
            let old = if side { STOCK.to_vec() } else { initial() };
            std::fs::write(&path, &old).unwrap();
            let mut value = disk(&path, side).unwrap();
            value.root.child_mut("progress").buf = vec![SVal::Num(37.)];
            let lock = lock_generation(&path).unwrap();
            let io = AsyncIo::spawn();
            value.persist(&path, Some(&io), false).unwrap();
            assert!(io.flush_all_durable().unwrap_err().contains("busy"));
            assert_eq!(std::fs::read(&path).unwrap(), old);
            assert!(!companion(&path).exists());
            drop(lock);
            io.flush_all_durable().unwrap();
            let next = disk(&path, side).unwrap();
            assert_eq!(next.root.child("progress").unwrap().buf, [SVal::Num(37.)]);
        }
    }

    #[test]
    fn original_change_and_competing_writer_block_stale_commits_and_retries() {
        for side in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("stock.sav");
            std::fs::write(&path, if side { STOCK.to_vec() } else { initial() }).unwrap();
            let mut a = disk(&path, side).unwrap();
            let mut b = disk(&path, side).unwrap();
            a.root.child_mut("progress").buf = vec![SVal::Num(1.)];
            b.root.child_mut("progress").buf = vec![SVal::Num(2.)];
            a.persist(&path, None, true).unwrap();
            let target = if side { companion(&path) } else { path.clone() };
            let committed = std::fs::read(&target).unwrap();
            let io = AsyncIo::spawn();
            b.persist(&path, Some(&io), false).unwrap();
            assert!(io.flush_all_durable().unwrap_err().contains("changed externally"));
            io.poll_background_failures(Instant::now() + Duration::from_secs(10));
            assert!(io.flush_all_durable().unwrap_err().contains("changed externally"));
            assert_eq!(std::fs::read(&target).unwrap(), committed);
            if side {
                let mut other = STOCK.to_vec();
                other[17] ^= 1;
                std::fs::write(&path, &other).unwrap();
                assert!(a
                    .persist(&path, None, true)
                    .unwrap_err()
                    .contains("original binary savefile changed"));
                assert!(disk(&path, true).err().unwrap().contains("refusing stale sidecar"));
                assert_eq!(std::fs::read(&path).unwrap(), other);
                assert_eq!(std::fs::read(&target).unwrap(), committed);
            }
        }
    }

    #[test]
    fn malformed_or_dangling_snapshot_fails_closed() {
        let bytes = initial();
        for n in [0, 1, MAGIC.len(), MAGIC.len() + 31, bytes.len() - 1] {
            assert!(load(&mut Data::default(), &bytes[..n], None).is_err());
        }
        let mut broken = bytes.clone();
        *broken.last_mut().unwrap() ^= 1;
        assert!(load(&mut Data::default(), &broken, None)
            .unwrap_err()
            .contains("SHA-256"));
        let body = checked_body(&bytes, MAGIC).unwrap();
        for bad in [vec![255], vec![0, 1, 0, 0, 0, 255], vec![0; 10]] {
            assert!(load(&mut Data::default(), &wrap(&[body, &bad].concat()), None).is_err());
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("stock.sav");
        std::fs::write(&path, &bytes).unwrap();
        let mut d = disk(&path, false).unwrap();
        d.root.child_mut("objects").clear_buffer();
        assert!(d.persist(&path, None, true).unwrap_err().contains("dangling"));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let mut d = disk(&path, false).unwrap();
        d.root.child_mut("objects").kids.retain(|(name, _)| name != ".0");
        assert!(d.persist(&path, None, true).unwrap_err().contains("dangling object"));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let mut resource = Data::default();
        resource.load(STOCK).unwrap();
        assert!(!resource.read_only_binary);
    }
}
