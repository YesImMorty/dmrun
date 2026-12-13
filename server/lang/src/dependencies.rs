//! Filesystem observations that can change the preprocessed program.
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Dependencies {
    parents: BTreeMap<PathBuf, Option<PathBuf>>,
    files: BTreeMap<PathBuf, Option<Stamp>>,
    probes: BTreeMap<PathBuf, bool>,
    // Path equality normalizes repeated separators and interior dots. Resource
    // literals retain their spelling in DM, even for the same filesystem entry.
    resources: BTreeMap<OsString, Option<PathBuf>>,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Stamp {
    target: Option<PathBuf>,
    len: u64,
    modified: SystemTime,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let entry = fs::symlink_metadata(path).ok()?;
    let (target, stat) = if entry.is_symlink() {
        (Some(path.canonicalize().ok()?), fs::metadata(path).ok()?)
    } else { (None, entry) };
    if !stat.is_file() { return None; }
    Some(Stamp { target, len: stat.len(), modified: stat.modified().ok()? })
}

pub(crate) fn resolve_resource(path: &Path) -> Option<PathBuf> {
    let resolved = crate::fix_case(path);
    resolved.is_file().then(|| resolved.into_owned())
}

impl Dependencies {
    pub(crate) fn include(&mut self, path: &Path) {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        self.parents.entry(parent.into()).or_insert_with(|| parent.canonicalize().ok());
        self.probes.remove(path);
        self.files.entry(path.into()).or_insert_with(|| stamp(path));
    }

    pub(crate) fn file_stamp(&self, path: &Path) -> Option<(SystemTime, u64)> {
        let stamp = self.files.get(path)?.as_ref()?;
        Some((stamp.modified, stamp.len))
    }

    pub(crate) fn probe(&mut self, path: &Path, present: bool) {
        if !self.files.contains_key(path) { self.probes.entry(path.into()).or_insert(present); }
    }

    pub(crate) fn resource(&mut self, path: PathBuf) -> Option<PathBuf> {
        if let Some(resolved) = self.resources.get(path.as_os_str()) { return resolved.clone(); }
        let resolved = resolve_resource(&path);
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
        let valid_file = |(p, s): (&PathBuf, &Option<Stamp>)| s.is_some() && *s == stamp(p);
        let valid_resource = |(raw, found): (&OsString, &Option<PathBuf>)| {
            let path = Path::new(raw);
            let expected = found.as_deref().map(Path::as_os_str);
            if expected == Some(raw.as_os_str()) {
                path.is_file()
            } else {
                resolve_resource(path).as_deref().map(Path::as_os_str) == expected
            }
        };
        let valid_parent = |(p, old): (&PathBuf, &Option<PathBuf>)| old.is_some() && p.canonicalize().ok() == *old;
        let valid_probe = |(p, found): (&PathBuf, &bool)| p.is_file() == *found;
        if self.files.len() + self.resources.len() + self.probes.len() < 128 {
            self.parents.iter().all(valid_parent) && self.files.iter().all(valid_file) && self.resources.iter().all(valid_resource)
                && self.probes.iter().all(valid_probe)
        } else {
            self.parents.par_iter().all(valid_parent) && self.files.par_iter().all(valid_file) && self.resources.par_iter().all(valid_resource)
                && self.probes.par_iter().all(valid_probe)
        }
    }

    /// Return a human-readable description of the first dependency that is no
    /// longer valid, or `None` if all recorded dependencies still match.
    pub fn first_changed_reason(&self) -> Option<String> {
        for (p, old) in &self.parents {
            let now = p.canonicalize().ok();
            if old.is_none() || now != *old {
                return Some(format!(
                    "parent directory {:?} changed (cached={:?}, current={:?})",
                    p, old, now
                ));
            }
        }
        for (p, old) in &self.files {
            let now = stamp(p);
            if old.is_none() || now != *old {
                let detail = match (old, &now) {
                    (None, _) => "unavailable at compile time",
                    (Some(_), None) => "missing or not a regular file",
                    (Some(a), Some(b)) if a.target != b.target => "symlink target changed",
                    (Some(a), Some(b)) if a.len != b.len => "file size changed",
                    _ => "mtime changed",
                };
                return Some(format!("file {:?} ({detail})", p));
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
                let actual = resolve_resource(path);
                if actual.as_deref().map(Path::as_os_str) != expected {
                    return Some(format!(
                        "resource {:?} changed (cached={:?}, current={:?})",
                        path, found, actual
                    ));
                }
            }
        }
        for (p, found) in &self.probes {
            let now = p.is_file();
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
    fn resource_probes_preserve_lexically_distinct_literal_spellings() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut deps = Dependencies::default();
        for raw in ["src/ast.rs", "src//ast.rs", "src/./ast.rs"] {
            let path = root.join(raw);
            assert_eq!(deps.resource(path.clone()).unwrap().as_os_str(), path.as_os_str());
        }
        assert!(deps.current());
        assert_eq!(deps.resources.len(), 3);
    }
}
