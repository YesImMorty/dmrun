//! The resource bytes available when the world starts, independent of later
//! filesystem writes. Share one immutable archive per game and only its index in RAM.
use super::*;
use crate::net::{open_regular, safe_join, CachedFile};
use std::fs::File;
use std::io::{self, BufWriter};
use std::path::Path;
use std::sync::Arc;

struct Entry {
    offset: u64,
    len: u64,
    native_allowed: bool,
}

pub(crate) struct CompiledResources {
    archive: Arc<File>,
    entries: HashMap<String, Option<Entry>>,
    pub(crate) asset_hash: String,
}

fn native_source(root: &Path, source: &Path) -> Option<PathBuf> {
    let relative = source.strip_prefix(root).ok();
    // A canonical Windows game root may have a verbatim prefix while an
    // absolute resource literal uses an ordinary drive or UNC spelling.
    #[cfg(windows)]
    let relative = relative.or_else(|| {
        let canonical_root = root.canonicalize().ok()?;
        let parent = source.ancestors().find(|p| p.canonicalize().ok().as_ref() == Some(&canonical_root))?;
        source.strip_prefix(parent).ok()
    });
    safe_join(root, relative?.to_str()?, true)
}

impl Vm {
    pub(crate) fn snapshot_declared_resources(&mut self, maps: &[PathBuf]) -> anyhow::Result<()> {
        use anyhow::Context;
        if self.compiled_resources.is_some(){return Ok(())}
        let mut map_names = Vec::new();
        for map in maps {
            let source = std::fs::read(map)?;
            if !source.contains(&b'\'') { continue; }
            // Map overrides are parsed outside the DM preprocessor. Include
            // their literals even if the first read occurs after world/New.
            let lexer = dm::lexer::Lexer::new(&self.ctx, self.ctx.register_file(map), &source[..]);
            for token in lexer {
                if let dm::lexer::Token::Resource(path) = token.token { map_names.push(path); }
            }
        }
        let names = &self.resource_refs.get_mut().by_id;
        if names.is_empty() && map_names.is_empty() { return Ok(()); }
        let mut archive = BufWriter::new(tempfile::tempfile()?);
        let mut entries = HashMap::default();
        let mut offset = 0;
        for name in names.iter().map(AsRef::as_ref).chain(map_names.iter().map(String::as_str)) {
            let path = name.replace('\\', "/");
            if entries.contains_key(&path) { continue; }
            #[cfg(windows)]
            let declared = self.rsc_root.join(path.replace('/', "\\"));
            #[cfg(not(windows))]
            let declared = self.rsc_root.join(&path);
            let source = dm::fix_case(&declared);
            crate::standby::opened(&source);
            let allowed = if path.split('/').any(|part| part == "..") {
                None
            } else {
                native_source(&self.rsc_root, &source)
            };
            // Copy from the very path approved for native publication.
            let entry = match open_regular(allowed.as_deref().unwrap_or(&source)) {
                Ok(Some((mut file, _))) => {
                    let len = io::copy(&mut file, &mut archive)
                        .with_context(|| format!("snapshot resource {path}"))?;
                    let start = offset;
                    offset += len;
                    Some(Entry { offset: start, len, native_allowed: allowed.is_some() })
                }
                Ok(None) => None,
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(e).with_context(|| format!("open resource {path}")),
            };
            entries.insert(path, entry);
        }
        let mut archive = archive.into_inner()?;
        // Hash the immutable archive once. A warm world keeps the same Arc.
        let asset_hash = if crate::replay_visual::is_enabled() {
            use sha2::Digest;
            use std::io::Seek;
            archive.rewind()?;
            let mut hash = sha2::Sha256::new();
            io::copy(&mut archive, &mut hash)?;
            format!("{:x}", hash.finalize())
        } else {
            String::new()
        };
        self.compiled_resources = Some(Arc::new(CompiledResources { archive: Arc::new(archive), entries, asset_hash }));
        Ok(())
    }

    pub(crate) fn compiled_browser_resource(&self, resource: &ResourceFile) -> io::Result<Option<(CachedFile, bool)>> {
        let ResourceFile::Cached(name) = resource.normalized() else { return Ok(None) };
        let Some(snapshot) = &self.compiled_resources else { return Ok(None) };
        let Some(entry) = snapshot.entries.get(name.as_ref()) else { return Ok(None) };
        let entry = entry.as_ref().ok_or(io::ErrorKind::NotFound)?;
        let file = CachedFile::archive(snapshot.archive.clone(), entry.offset, entry.len)?;
        Ok(Some((file, entry.native_allowed)))
    }

    pub(crate) fn read_resource(&self, resource: &ResourceFile) -> io::Result<Vec<u8>> {
        if let Some((file, _)) = self.compiled_browser_resource(resource)? {
            return file.read_vec(usize::MAX);
        }
        let normalized = resource.normalized();
        let path = Path::new(normalized.as_ref());
        crate::standby::opened(path);
        if self.standby_mode && crate::standby::overlay_active() {
            return match crate::standby::overlay_read_path(path) {
                crate::standby::OverlayRead::Deleted => {
                    Err(io::Error::new(io::ErrorKind::NotFound, "deleted in standby overlay"))
                }
                crate::standby::OverlayRead::Overlay(staged) => std::fs::read(&staged),
                crate::standby::OverlayRead::Real => std::fs::read(path),
            };
        }
        if let Some(bytes) = self.ext.sf.io_latest_savefile_bytes(path) {
            return Ok(bytes.to_vec());
        }
        self.ext.sf.io_flush_path(path);
        std::fs::read(path)
    }

    pub(crate) fn read_resource_limited(&self, resource: &ResourceFile, max: usize) -> io::Result<Vec<u8>> {
        if let Some((file, _)) = self.compiled_browser_resource(resource)? {
            return file.read_vec(max);
        }
        let normalized = resource.normalized();
        let path = Path::new(normalized.as_ref());
        crate::standby::opened(path);
        if self.standby_mode && crate::standby::overlay_active() {
            return match crate::standby::overlay_read_path(path) {
                crate::standby::OverlayRead::Deleted => {
                    Err(io::Error::new(io::ErrorKind::NotFound, "deleted in standby overlay"))
                }
                crate::standby::OverlayRead::Overlay(staged) => CachedFile::from(staged).read_vec(max),
                crate::standby::OverlayRead::Real => {
                    CachedFile::from(std::path::PathBuf::from(normalized.as_ref())).read_vec(max)
                }
            };
        }
        if let Some(bytes) = self.ext.sf.io_latest_savefile_bytes(path) {
            if bytes.len() > max {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "file exceeds size limit"));
            }
            return Ok(bytes.to_vec());
        }
        self.ext.sf.io_flush_path(path);
        CachedFile::from(std::path::PathBuf::from(normalized.as_ref())).read_vec(max)
    }

    pub(crate) fn read_resource_text(&self, resource: &ResourceFile) -> io::Result<String> {
        String::from_utf8(self.read_resource(resource)?).map_err(io::Error::other)
    }

    /// Return the byte size of a DM file/resource for `length()` / `length_char()` / `lentext()`,
    /// or `None` if the resource does not exist (matching BYOND's `null` return).
    pub(crate) fn resource_byte_len(&self, resource: &ResourceFile) -> Option<u64> {
        let normalized = resource.normalized();
        if let ResourceFile::Cached(name) = &normalized {
            if let Some(snapshot) = &self.compiled_resources {
                if let Some(entry) = snapshot.entries.get(name.as_ref()) {
                    return entry.as_ref().map(|e| e.len);
                }
            }
        }
        let path = Path::new(normalized.as_ref());
        crate::standby::opened(path);
        if self.standby_mode && crate::standby::overlay_active() {
            return match crate::standby::overlay_read_path(path) {
                crate::standby::OverlayRead::Deleted => None,
                crate::standby::OverlayRead::Overlay(staged) => std::fs::metadata(staged).ok().map(|m| m.len()),
                crate::standby::OverlayRead::Real => std::fs::metadata(path).ok().map(|m| m.len()),
            };
        }
        if let Some(bytes) = self.ext.sf.io_latest_savefile_bytes(path) {
            return Some(bytes.len() as u64);
        }
        self.ext.sf.io_flush_path(path);
        if let Ok(meta) = std::fs::metadata(path) {
            return Some(meta.len());
        }
        if matches!(normalized, ResourceFile::Cached(_)) {
            let raw = self.rsc_root.join(path);
            let joined = dm::fix_case(&raw);
            if let Ok(meta) = std::fs::metadata(joined) {
                return Some(meta.len());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_lookup_keeps_bytes_and_native_scope_after_source_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("game");
        std::fs::create_dir(&root).unwrap();
        let inside = root.join("Real.css");
        let outside = dir.path().join("other.css");
        std::fs::write(&inside, b"inside").unwrap();
        std::fs::write(&outside, b"outside").unwrap();
        let ctx = Box::leak(Box::new(dm::Context::default()));
        let tree = Box::leak(Box::new(ObjectTree::with_builtins()));
        let mut vm = Vm::new(ctx, tree, root.clone(), Default::default());
        let declare = |vm: &mut Vm, name: &str| {
            let name = ResourceName::from(name);
            vm.resource_refs.get_mut().intern(&name);
            ResourceFile::Cached(name)
        };
        let local = declare(&mut vm, "real.css");
        let absolute = declare(&mut vm, inside.to_str().unwrap());
        let external = declare(&mut vm, outside.to_str().unwrap());
        let missing = declare(&mut vm, "missing.css");
        #[cfg(unix)]
        let (linked, escape) = {
            use std::os::unix::fs::symlink;
            let assets = dir.path().join("shared");
            std::fs::create_dir(&assets).unwrap();
            std::fs::write(assets.join("asset.css"), b"shared").unwrap();
            symlink(&assets, root.join("assets")).unwrap();
            symlink(&outside, assets.join("escape.css")).unwrap();
            (declare(&mut vm, "assets/asset.css"), declare(&mut vm, "assets/escape.css"))
        };
        vm.snapshot_declared_resources(&[]).unwrap();
        std::fs::write(&inside, b"replaced").unwrap();
        std::fs::remove_file(&outside).unwrap();
        std::fs::write(root.join("missing.css"), b"late").unwrap();
        for (resource, expected, native) in [
            (&local, b"inside".as_slice(), true), (&absolute, b"inside", true), (&external, b"outside", false),
            #[cfg(unix)]
            (&linked, b"shared", true),
            #[cfg(unix)]
            (&escape, b"outside", false),
        ] {
            let (file, allowed) = vm.compiled_browser_resource(resource).unwrap().unwrap();
            assert_eq!(allowed, native);
            assert_eq!(&*file.read_limited(expected.len()).unwrap(), expected);
            assert_eq!(vm.read_resource(resource).unwrap(), expected);
        }
        assert_eq!(vm.compiled_browser_resource(&missing).unwrap_err().kind(), io::ErrorKind::NotFound);
        let dynamic = ResourceFile::from(inside.to_str().unwrap());
        assert!(vm.compiled_browser_resource(&dynamic).unwrap().is_none());
        assert_eq!(vm.read_resource(&dynamic).unwrap(), b"replaced");
        assert!(vm.compiled_browser_resource(&ResourceFile::Cached("unknown".into())).unwrap().is_none());
        let (held, _) = vm.compiled_browser_resource(&local).unwrap().unwrap();
        drop(vm);
        assert_eq!(&*held.read_limited(6).unwrap(), b"inside");
    }
}
