//! Filesystem observations that can change the preprocessed program.
use crate::paths::{extension_is, CaseCache};
use crate::FastMap;
use std::collections::HashMap;
use std::io::Read;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Dependencies {
    unstable: bool,
    parents: FastMap<PathBuf, Option<PathBuf>>,
    files: FastMap<PathBuf, Option<Stamp>>,
    probes: FastMap<PathBuf, bool>,
    // Path equality normalizes repeated separators and interior dots. Resource
    // literals retain their spelling in DM, even for the same filesystem entry.
    resources: FastMap<OsString, Option<PathBuf>>,
}

/// Metadata used by the live watcher. Even Unix change times can alias
/// within one filesystem clock tick, so they do not stand in for source hashes.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub struct FileStamp {
    pub modified: SystemTime,
    pub len: u64,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl FileStamp {
    pub fn from_metadata(stat: &fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            modified: stat.modified().ok()?,
            len: stat.len(),
            #[cfg(unix)]
            identity: (stat.dev(), stat.ino(), stat.ctime(), stat.ctime_nsec()),
        })
    }
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Stamp {
    target: Option<PathBuf>,
    file: FileStamp,
    // Lexer bytes for DM/DME, streamed file bytes for direct DMM/DMP/DMF/DMS
    // includes. Never infer equal content from timestamps or file identity.
    digest: Option<[u8; 32]>,
}

fn direct_resource(path: &Path) -> bool {
    ["dmm", "dmp", "dmf", "dms"].iter().any(|ext| extension_is(path, ext))
}

fn file_digest(path: &Path, now: &Stamp) -> Option<[u8; 32]> {
    let file = fs::File::open(path).ok()?;
    if FileStamp::from_metadata(&file.metadata().ok()?)? != now.file { return None; }
    let mut hash = Sha256::new();
    let count = std::io::copy(&mut file.take(now.file.len.saturating_add(1)), &mut hash).ok()?;
    if count != now.file.len { return None; }
    Some(hash.finalize().into())
}

fn stamp(path: &Path) -> Option<Stamp> {
    let entry = fs::symlink_metadata(path).ok()?;
    let (target, stat) = if entry.is_symlink() {
        (Some(path.canonicalize().ok()?), fs::metadata(path).ok()?)
    } else { (None, entry) };
    if !stat.is_file() { return None; }
    Some(Stamp { target, file: FileStamp::from_metadata(&stat)?, digest: None })
}

impl Dependencies {
    pub(crate) fn include(&mut self, path: &Path) {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if !self.parents.contains_key(parent) {
            self.parents.insert(parent.into(), parent.canonicalize().ok());
        }
        if self.probes.remove(path) == Some(false) { self.unstable = true; }
        self.files.entry(path.into()).or_insert_with(|| {
            let mut observed = stamp(path)?;
            // These direct includes are reopened at runtime. A fresh checkout
            // replaces their inodes along with the DM sources. Keep the same
            // proof of byte equality even for the inputs we do not tokenize.
            if direct_resource(path) {
                observed.digest = file_digest(path, &observed);
            }
            Some(observed)
        });
    }

    pub(crate) fn source(&mut self, path: &Path, bytes: &[u8], overlay: bool) {
        let Some(Some(stamp)) = self.files.get_mut(path) else {
            self.unstable = true;
            return;
        };
        let digest = Sha256::digest(bytes).into();
        if overlay || bytes.len() as u64 != stamp.file.len
            || stamp.digest.replace(digest).is_some_and(|old| old != digest)
        {
            self.unstable = true;
        }
    }

    pub(crate) fn file_stamp(&self, path: &Path) -> Option<FileStamp> {
        Some(self.files.get(path)?.as_ref()?.file)
    }

    pub(crate) fn canonical_file_path(&self, path: &Path) -> Option<PathBuf> {
        let stamp = self.files.get(path)?.as_ref()?;
        if let Some(target) = &stamp.target {
            return Some(target.clone());
        }
        let name = path.file_name()?;
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let canon_parent = self.parents.get(parent)?.as_ref()?;
        Some(canon_parent.join(name))
    }

    pub(crate) fn probe(&mut self, path: &Path, present: bool) {
        if self.files.contains_key(path) {
            self.unstable |= !present;
        } else {
            self.unstable |= *self.probes.entry(path.into()).or_insert(present) != present;
        }
    }

    pub(crate) fn record_resolution(&mut self, path: PathBuf, found: &Path) {
        let resolved = self.resources.entry(path.into_os_string()).or_insert_with(|| Some(found.to_owned()));
        self.unstable |= resolved.as_deref() != Some(found);
    }

    pub(crate) fn resource(&mut self, path: PathBuf, cache: &CaseCache) -> Option<PathBuf> {
        if let Some(resolved) = self.resources.get(path.as_os_str()) { return resolved.clone(); }
        let resolved = cache.file(&path).map(|p| p.into_owned());
        self.resources.insert(path.into_os_string(), resolved.clone());
        resolved
    }

    pub fn included_files(&self) -> impl Iterator<Item = &Path> {
        self.files.keys().map(PathBuf::as_path)
    }

    pub fn resolved_resources(&self) -> impl Iterator<Item = (&std::ffi::OsStr, Option<&Path>)> {
        self.resources
            .iter()
            .map(|(raw, resolved)| (raw.as_os_str(), resolved.as_deref()))
    }

    pub fn current(&self) -> bool {
        self.verify(false).is_ok()
    }

    pub fn first_changed_reason(&self) -> Option<String> {
        self.verify(false).err()
    }

    /// On reuse only, accept metadata drift for identical source bytes. Keep
    /// the validated stamps for the lazy hot-reload journal, never re-stat later.
    pub fn validate_cache(&self) -> Result<HashMap<PathBuf, FileStamp>, String> {
        self.verify(true)
    }

    fn verify(&self, reuse: bool) -> Result<HashMap<PathBuf, FileStamp>, String> {
        if self.unstable { return Err("inconsistent observations or unsaved overlay".into()); }
        let inspect = |(p, old): (&PathBuf, &Option<Stamp>)| {
            let now = stamp(p);
            let detail = match (old, &now) {
                (None, _) => "unavailable at compile time",
                (Some(_), None) => "missing or not a regular file",
                (Some(a), Some(b)) if a.target != b.target => "symlink target changed",
                (Some(a), Some(b)) if a.file.len != b.file.len => "file size changed",
                // A failed direct-include read is not a metadata-only dependency.
                // Reject both fresh observations and older incomplete manifests.
                (Some(a), Some(_)) if a.digest.is_none() && direct_resource(p) =>
                    "missing direct include digest",
                (Some(a), Some(b)) if a.file != b.file && (!reuse || a.digest.is_none()) =>
                    "metadata changed",
                (Some(a), Some(b)) => {
                    let digest = a.digest.as_ref()?;
                    match file_digest(p, b) {
                        Some(ref bytes) if bytes != digest => "source content changed",
                        Some(_) if a.file != b.file => return Some(Ok((p.clone(), b.file))),
                        Some(_) => return None,
                        None => "cannot read stable source",
                    }
                }
            };
            Some(Err(format!("file {:?} ({detail})", p)))
        };
        let parallel = self.files.len() + self.resources.len() + self.probes.len() >= 128;
        let changes: HashMap<_, _> = if parallel {
            self.files.par_iter().filter_map(inspect).collect::<Result<_, _>>()?
        } else {
            self.files.iter().filter_map(inspect).collect::<Result<_, _>>()?
        };
        // Check paths again *after* all hashing, catching changes to an early
        // input while a later one was being read. No open handles are retained.
        let still_current = |(p, old): (&PathBuf, &Option<Stamp>)| {
            if let (Some(old), Some(now)) = (old, stamp(p)) {
                if old.target == now.target && *changes.get(p).unwrap_or(&old.file) == now.file {
                    return Ok(());
                }
            }
            Err(format!("file {:?} changed during validation", p))
        };
        if parallel {
            self.files.par_iter().try_for_each(still_current)?;
        } else {
            self.files.iter().try_for_each(still_current)?;
        }
        let cache = CaseCache::default();
        let valid_resource = |(raw, found): (&OsString, &Option<PathBuf>)| {
            let path = Path::new(raw);
            let expected = found.as_deref().map(Path::as_os_str);
            if expected == Some(raw.as_os_str()) {
                path.is_file()
            } else {
                cache.file(path).as_deref().map(Path::as_os_str) == expected
            }
        };
        let valid_parent = |(p, old): (&PathBuf, &Option<PathBuf>)| old.is_some() && p.canonicalize().ok() == *old;
        let valid_probe = |(p, found): (&PathBuf, &bool)| cache.file(p).is_some() == *found;
        let valid = if parallel {
            self.parents.par_iter().all(valid_parent) && self.resources.par_iter().all(valid_resource)
                && self.probes.par_iter().all(valid_probe)
        } else {
            self.parents.iter().all(valid_parent) && self.resources.iter().all(valid_resource)
                && self.probes.iter().all(valid_probe)
        };
        if !valid {
            return Err(self.other_change(&cache).unwrap_or_else(|| "unstable dependency".into()));
        }
        Ok(changes)
    }

    fn other_change(&self, cache: &CaseCache) -> Option<String> {
        for (p, old) in &self.parents {
            let now = p.canonicalize().ok();
            if old.is_none() || now != *old {
                return Some(format!(
                    "parent directory {:?} changed (cached={:?}, current={:?})",
                    p, old, now
                ));
            }
        }
        for (raw, found) in &self.resources {
            let path = Path::new(raw);
            let expected = found.as_deref().map(Path::as_os_str);
            if expected == Some(raw.as_os_str()) {
                if !path.is_file() {
                    return Some(format!("resource {:?} missing", path));
                }
            } else {
                let actual = cache.file(path);
                if actual.as_deref().map(Path::as_os_str) != expected {
                    return Some(format!(
                        "resource {:?} changed (cached={:?}, current={:?})",
                        path, found, actual
                    ));
                }
            }
        }
        for (p, found) in &self.probes {
            let now = cache.file(p).is_some();
            if now != *found {
                return Some(format!(
                    "probe {:?} changed (cached={}, current={})",
                    p, found, now
                ));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_is_bound_to_lexer_bytes_even_if_metadata_matches() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ast.rs");
        let mut bytes = fs::read(&path).unwrap();
        let mut deps = Dependencies::default();
        deps.include(&path);
        bytes[0] ^= 1;
        deps.source(&path, &bytes, false);
        assert!(!deps.current());
        assert!(deps.validate_cache().unwrap_err().contains("source content changed"));
        bytes[0] ^= 1;
        deps.source(&path, &bytes, false);
        assert!(!deps.current(), "inconsistent repeat include must remain invalid");
    }

    #[test]
    fn direct_includes_require_a_digest_even_if_metadata_matches() {
        let root = std::env::temp_dir().join(format!("dmrun-lang-direct-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for ext in ["dmm", "dmp", "dmf", "dms", "txt"] {
            let path = root.join(format!("input.{ext}"));
            fs::write(&path, b"fixture").unwrap();
            let mut deps = Dependencies::default();
            deps.include(&path);
            assert!(deps.current() && deps.validate_cache().is_ok());
            // Simulate a failed read after a successful stat, even as root.
            deps.files.get_mut(&path).unwrap().as_mut().unwrap().digest = None;
            if ext == "txt" {
                assert!(deps.current() && deps.validate_cache().is_ok());
            } else {
                assert!(deps.first_changed_reason().unwrap().contains("missing direct include digest"));
                assert!(deps.validate_cache().unwrap_err().contains("missing direct include digest"));
            }
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn contradictory_probe_is_not_erased_by_a_subsequent_include() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ast.rs");
        let mut deps = Dependencies::default();
        deps.probe(&path, false);
        deps.probe(&path, true);
        deps.include(&path);
        assert!(!deps.current());
    }

    #[test]
    fn resource_probes_preserve_lexically_distinct_literal_spellings() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut deps = Dependencies::default();
        for raw in ["src/ast.rs", "src//ast.rs", "src/./ast.rs"] {
            let path = root.join(raw);
            assert_eq!(deps.resource(path.clone(), &CaseCache::default()).unwrap().as_os_str(), path.as_os_str());
        }
        assert!(deps.current());
        assert_eq!(deps.resources.len(), 3);
    }
}
