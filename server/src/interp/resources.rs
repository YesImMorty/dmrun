//! The resource bytes available when the world starts, independent of later
//! filesystem writes. Share one immutable archive per game and only its index in RAM.
use super::*;
use crate::net::{open_regular, safe_join, CachedFile};
use rayon::prelude::*;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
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

impl CompiledResources {
    pub(crate) fn contains(&self, path: &str) -> bool {
        self.entries.get(path).is_some_and(Option::is_some)
    }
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

#[cfg(unix)]
enum TopLink {
    Regular,
    Symlink(Option<PathBuf>),
}

enum LoadedResource {
    Missing,
    Bytes(Vec<u8>),
    File(File),
}

const PARALLEL_READ_MAX_BYTES: u64 = 4 * 1024 * 1024;
const PARALLEL_BATCH_SIZE: usize = 256;

fn open_and_load_regular(path: &Path, prechecked_file: bool) -> io::Result<LoadedResource> {
    let opened = if prechecked_file {
        let mut options = File::options();
        options.read(true);
        #[cfg(target_os = "linux")]
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
        let file = options.open(path)?;
        let meta = file.metadata()?;
        meta.is_file().then_some((file, meta.len()))
    } else {
        open_regular(path)?
    };
    let Some((mut file, len)) = opened else {
        return Ok(LoadedResource::Missing);
    };
    if len <= PARALLEL_READ_MAX_BYTES {
        let mut buf = Vec::with_capacity(len as usize);
        file.read_to_end(&mut buf)?;
        Ok(LoadedResource::Bytes(buf))
    } else {
        Ok(LoadedResource::File(file))
    }
}

impl Vm {
    pub(crate) fn snapshot_declared_resources(&mut self, maps: &[PathBuf]) -> anyhow::Result<()> {
        use anyhow::Context;
        if self.compiled_resources.is_some(){return Ok(())}
        let prof = crate::settings::env_var_os("DMRUN_STARTUP_PROFILE").is_some();
        let t_start = std::time::Instant::now();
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
        let t_maps = t_start.elapsed();
        let names = &self.resource_refs.get_mut().by_id;
        if names.is_empty() && map_names.is_empty() { return Ok(()); }

        let mut seen = HashSet::with_capacity_and_hasher(names.len() + map_names.len(), Default::default());
        let mut unique_paths = Vec::with_capacity(names.len() + map_names.len());
        for name in names.iter().map(AsRef::as_ref).chain(map_names.iter().map(String::as_str)) {
            let path = if name.contains('\\') { name.replace('\\', "/") } else { name.to_owned() };
            if seen.insert(path.clone()) {
                unique_paths.push(path);
            }
        }

        let rsc_root = &self.rsc_root;
        #[cfg(unix)]
        let canonical_root = rsc_root.canonicalize().ok();
        #[cfg(unix)]
        let (top_links, canon_parents) = {
            use std::ffi::OsString;
            use std::path::Component;
            let mut top_links: HashMap<OsString, TopLink> = HashMap::default();
            let mut canon_parents: HashMap<PathBuf, Option<PathBuf>> = HashMap::default();
            if let Some(ref cr) = canonical_root {
                canon_parents.insert(rsc_root.clone(), Some(cr.clone()));
            }
            for p in &unique_paths {
                let rel = Path::new(p);
                if rel.is_absolute() {
                    continue;
                }
                if let Some(Component::Normal(first)) = rel.components().next() {
                    if !top_links.contains_key(first) {
                        let link_path = rsc_root.join(first);
                        let entry = match link_path.symlink_metadata() {
                            Ok(meta) if meta.file_type().is_symlink() => {
                                TopLink::Symlink(link_path.canonicalize().ok())
                            }
                            _ => TopLink::Regular,
                        };
                        top_links.insert(first.to_os_string(), entry);
                    }
                }
                if let Some(parent) = rel.parent() {
                    if !parent.as_os_str().is_empty() {
                        let full_parent = rsc_root.join(parent);
                        canon_parents
                            .entry(full_parent)
                            .or_insert_with_key(|dir| dir.canonicalize().ok());
                    }
                }
            }
            (top_links, canon_parents)
        };

        let mut archive = BufWriter::with_capacity(1024 * 1024, tempfile::tempfile()?);
        let mut entries = HashMap::with_capacity_and_hasher(unique_paths.len(), Default::default());
        let mut offset = 0u64;

        for chunk in unique_paths.chunks(PARALLEL_BATCH_SIZE) {
            let loaded: Vec<_> = chunk
                .par_iter()
                .map(|path| {
                    #[cfg(windows)]
                    let declared = rsc_root.join(path.replace('/', "\\"));
                    #[cfg(not(windows))]
                    let declared = rsc_root.join(path);
                    let source = dm::fix_case(&declared).into_owned();
                    let has_dotdot = path.split('/').any(|part| part == "..");

                    #[cfg(unix)]
                    let (allowed, fast_missing, prechecked_file) = if has_dotdot {
                        (None, false, false)
                    } else if let Ok(rel) = source.strip_prefix(rsc_root) {
                        use std::path::Component;
                        let mut comps = rel.components();
                        let first_normal = match comps.next() {
                            Some(Component::Normal(f)) => Some(f),
                            _ => None,
                        };
                        let clean_rel = first_normal.is_some()
                            && comps.all(|c| matches!(c, Component::Normal(_)));
                        if clean_rel {
                            match source.symlink_metadata() {
                                Err(e) if e.kind() == io::ErrorKind::NotFound => (None, true, false),
                                Ok(meta) if !meta.file_type().is_symlink() => {
                                    if !meta.is_file() {
                                        (None, true, false)
                                    } else {
                                        let first = first_normal.unwrap();
                                        let fast_allowed = source
                                            .parent()
                                            .and_then(|p| canon_parents.get(p))
                                            .and_then(|cp| cp.as_ref())
                                            .zip(source.file_name())
                                            .zip(top_links.get(first))
                                            .and_then(|((cp, fname), tl)| {
                                                let base = match tl {
                                                    TopLink::Symlink(t) => t.as_ref()?,
                                                    TopLink::Regular => canonical_root.as_ref()?,
                                                };
                                                let canon = cp.join(fname);
                                                Some(canon.starts_with(base).then_some(canon))
                                            });
                                        match fast_allowed {
                                            Some(resolved) => (resolved, false, true),
                                            None => (native_source(rsc_root, &source), false, true),
                                        }
                                    }
                                }
                                _ => (native_source(rsc_root, &source), false, false),
                            }
                        } else {
                            (native_source(rsc_root, &source), false, false)
                        }
                    } else {
                        (None, false, false)
                    };

                    #[cfg(not(unix))]
                    let (allowed, fast_missing, prechecked_file) = (
                        if has_dotdot { None } else { native_source(rsc_root, &source) },
                        false,
                        false,
                    );

                    if fast_missing {
                        return (path.as_str(), source, allowed.is_some(), Ok(LoadedResource::Missing));
                    }
                    // Copy from the very path approved for native publication.
                    let target = allowed.as_deref().unwrap_or(&source);
                    let res = open_and_load_regular(target, prechecked_file);
                    (path.as_str(), source, allowed.is_some(), res)
                })
                .collect();

            for (path, source, native_allowed, res) in loaded {
                crate::standby::opened(&source);
                let entry = match res {
                    Ok(LoadedResource::Bytes(bytes)) => {
                        archive
                            .write_all(&bytes)
                            .with_context(|| format!("snapshot resource {path}"))?;
                        let start = offset;
                        let len = bytes.len() as u64;
                        offset += len;
                        Some(Entry { offset: start, len, native_allowed })
                    }
                    Ok(LoadedResource::File(mut file)) => {
                        let len = io::copy(&mut file, &mut archive)
                            .with_context(|| format!("snapshot resource {path}"))?;
                        let start = offset;
                        offset += len;
                        Some(Entry { offset: start, len, native_allowed })
                    }
                    Ok(LoadedResource::Missing) => None,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                    Err(e) => return Err(e).with_context(|| format!("open resource {path}")),
                };
                entries.insert(path.to_owned(), entry);
            }
        }
        let mut archive = archive.into_inner()?;
        if prof {
            eprintln!(
                "[rsc-profile] count={} bytes={:.1}MB map_scan={:.1}ms total={:.1}ms",
                unique_paths.len(),
                offset as f64 / (1024.0 * 1024.0),
                t_maps.as_secs_f64() * 1000.0,
                t_start.elapsed().as_secs_f64() * 1000.0
            );
        }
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

    /// Resolve a runtime filesystem resource path, falling back to `self.rsc_root`
    /// for uploaded prompt files when the process CWD differs from `rsc_root` (e.g. tests).
    /// Rejects path traversal so prompt-prefix resolution can never escape `<rsc_root>/tmp/dmrun-prompt/`.
    pub(crate) fn resolve_prompt_fs_path(&self, rel: &str) -> PathBuf {
        let p = Path::new(rel);
        if p.exists()
            || p.is_absolute()
            || !crate::prompt_upload::is_safe_prompt_rel_path(rel)
            || self.rsc_root.as_os_str().is_empty()
        {
            p.to_path_buf()
        } else {
            self.rsc_root.join(p)
        }
    }

    pub(crate) fn read_resource(&self, resource: &ResourceFile) -> io::Result<Vec<u8>> {
        if let Some((file, _)) = self.compiled_browser_resource(resource)? {
            return file.read_vec(usize::MAX);
        }
        let normalized = resource.normalized();
        let resolved = self.resolve_prompt_fs_path(normalized.as_ref());
        let path = resolved.as_path();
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
        let resolved = self.resolve_prompt_fs_path(normalized.as_ref());
        let path = resolved.as_path();
        crate::standby::opened(path);
        if self.standby_mode && crate::standby::overlay_active() {
            return match crate::standby::overlay_read_path(path) {
                crate::standby::OverlayRead::Deleted => {
                    Err(io::Error::new(io::ErrorKind::NotFound, "deleted in standby overlay"))
                }
                crate::standby::OverlayRead::Overlay(staged) => CachedFile::from(staged).read_vec(max),
                crate::standby::OverlayRead::Real => {
                    CachedFile::from(resolved).read_vec(max)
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
        CachedFile::from(resolved).read_vec(max)
    }

    pub(crate) fn read_resource_text(&self, resource: &ResourceFile) -> io::Result<String> {
        String::from_utf8(self.read_resource(resource)?).map_err(io::Error::other)
    }

    /// Return the byte size of a DM file/resource for `length()` / `length_char()` / `lentext()` / `lentext_char()`,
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
        let resolved = self.resolve_prompt_fs_path(normalized.as_ref());
        let path = resolved.as_path();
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
