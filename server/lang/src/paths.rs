//! DM path spelling and case-sensitive filesystem lookups.
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// Portable spelling for DM literals. Strip only filesystem verbatim prefixes,
/// never reinterpret a drive path as a path relative to the project on Unix.
pub(crate) fn normalize(text: &str) -> Cow<'_, str> {
    let path = if text.contains('\\') {
        Cow::Owned(text.replace('\\', "/"))
    } else {
        Cow::Borrowed(text)
    };
    if let Some(rest) = path.strip_prefix("//?/") {
        if drive_absolute(rest) {
            return Cow::Owned(rest.to_owned());
        }
        if rest
            .get(..4)
            .is_some_and(|s| s.eq_ignore_ascii_case("UNC/"))
        {
            return Cow::Owned(format!("//{}", &rest[4..]));
        }
    }
    path
}

pub(crate) fn drive_absolute(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'/', ..] if letter.is_ascii_alphabetic())
}

pub(crate) fn join(base: &Path, normalized: &str) -> PathBuf {
    if drive_absolute(normalized) {
        PathBuf::from(normalized)
    } else {
        base.join(normalized)
    }
}

pub(crate) fn extension_is(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
}

#[cfg(not(windows))]
mod case {
    use super::*;
    use crate::dependencies::FileStamp;
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::path::Component;
    use std::sync::Mutex;

    struct Directory {
        stamp: Option<FileStamp>,
        // None means more than one spelling. Exact paths always win.
        names: HashMap<OsString, Option<OsString>>,
    }

    /// One per preprocessing or validation pass, shared by validation workers.
    #[derive(Default)]
    pub(crate) struct CaseCache {
        dirs: Mutex<HashMap<PathBuf, Directory>>,
        persistent: bool,
        #[cfg(test)]
        pub(super) scans: std::sync::atomic::AtomicUsize,
    }

    impl CaseCache {
        fn correct(&self, path: &Path) -> Option<PathBuf> {
            // Start at the deepest existing ancestor. This also avoids
            // rescanning every component of long absolute project paths.
            let base = path
                .ancestors()
                .skip(1)
                .find(|p| p.exists())
                .unwrap_or(Path::new(""));
            let mut resolved = base.to_owned();
            for component in path.strip_prefix(base).ok()?.components() {
                resolved.push(component);
                let Component::Normal(name) = component else {
                    continue;
                };
                if resolved != path && resolved.exists() {
                    continue;
                }
                resolved.pop();
                let parent = if resolved.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    &resolved
                };
                let stamp = if self.persistent {
                    Some(FileStamp::from_metadata(&parent.metadata().ok()?)?)
                } else {
                    None
                };
                let mut dirs = self.dirs.lock().unwrap();
                if dirs.get(parent).is_none_or(|dir| dir.stamp != stamp) {
                    #[cfg(test)]
                    self.scans
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let mut names = HashMap::new();
                    for entry in parent.read_dir().ok()? {
                        let spelling = entry.ok()?.file_name();
                        names
                            .entry(spelling.to_ascii_lowercase())
                            .and_modify(|slot| *slot = None)
                            .or_insert(Some(spelling));
                    }
                    if self.persistent && dirs.len() >= 128 {
                        dirs.clear();
                    }
                    dirs.insert(parent.to_owned(), Directory { stamp, names });
                }
                let spelling = dirs[parent]
                    .names
                    .get(&name.to_ascii_lowercase())?
                    .as_ref()?;
                resolved.push(spelling);
            }
            Some(resolved)
        }

        pub(crate) fn file<'a>(&self, path: &'a Path) -> Option<Cow<'a, Path>> {
            if path.to_str().is_some_and(drive_absolute) {
                return None;
            }
            if path.is_file() {
                return Some(Cow::Borrowed(path));
            }
            let corrected = self.correct(path)?;
            corrected.is_file().then_some(Cow::Owned(corrected))
        }
    }

    pub(super) fn fix(path: &Path) -> Cow<'_, Path> {
        if path.exists() {
            return Cow::Borrowed(path);
        }
        // Standalone icon lookups outlive a compilation. Bound the cache and
        // recheck directory identity and timestamps on every fallback.
        thread_local! {
            static CACHE: CaseCache = CaseCache { persistent: true, ..CaseCache::default() };
        }
        CACHE
            .with(|cache| cache.correct(path))
            .map_or(Cow::Borrowed(path), Cow::Owned)
    }
}

#[cfg(windows)]
mod case {
    use super::*;
    #[derive(Default)]
    pub(crate) struct CaseCache;
    impl CaseCache {
        pub(crate) fn file<'a>(&self, path: &'a Path) -> Option<Cow<'a, Path>> {
            path.is_file().then_some(Cow::Borrowed(path))
        }
    }
    pub(super) fn fix(path: &Path) -> Cow<'_, Path> {
        Cow::Borrowed(path)
    }
}

pub(crate) use case::CaseCache;

/// Correct unambiguous ASCII case mismatches and DM separators.
pub fn fix_case(path: &Path) -> Cow<'_, Path> {
    #[cfg(not(windows))]
    if let Some(raw) = path.to_str().filter(|s| s.contains('\\')) {
        if !path.exists() {
            return Cow::Owned(case::fix(Path::new(normalize(raw).as_ref())).into_owned());
        }
    }
    case::fix(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_spelling_keeps_drives_unc_and_literal_components() {
        assert!(matches!(normalize("icons//./tool.dmi"), Cow::Borrowed(_)));
        assert_eq!(normalize(r"code\sub/file.dm"), "code/sub/file.dm");
        assert_eq!(
            normalize(r"\\?\C:\Games\station.dme"),
            "C:/Games/station.dme"
        );
        assert_eq!(
            normalize(r"\\?\UNC\server\share\icons"),
            "//server/share/icons"
        );
        assert_eq!(normalize(r"\\host\share\icons"), "//host/share/icons");
        assert_eq!(normalize(r"C:relative\a"), "C:relative/a");
        assert_eq!(
            join(Path::new("game"), "z:/code/a.dm"),
            Path::new("z:/code/a.dm")
        );
        assert!(!drive_absolute("x:name"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn exact_paths_win_and_ambiguous_case_never_selects_a_random_entry() {
        use std::fs;
        let root = std::env::temp_dir().join(format!("dm-case-{}", std::process::id()));
        let icons = root.join("Icons");
        fs::create_dir_all(&icons).unwrap();
        fs::write(icons.join("Ship.dmi"), b"a").unwrap();
        fs::write(icons.join("ship.dmi"), b"b").unwrap();
        let exact = icons.join("Ship.dmi");
        assert!(matches!(fix_case(&exact), Cow::Borrowed(_)));
        let ambiguous = root.join("icons/SHIP.DMI");
        assert_eq!(fix_case(&ambiguous), ambiguous);
        assert_eq!(fix_case(&root.join(r"icons\Ship.dmi")), exact);
        // A new compilation must never inherit the prior ambiguity.
        let cache = CaseCache::default();
        for _ in 0..100 {
            assert!(cache.file(&ambiguous).is_none());
            assert!(cache.file(&icons.join("missing.dmi")).is_none());
        }
        assert_eq!(cache.scans.load(std::sync::atomic::Ordering::Relaxed), 2);
        fs::remove_file(icons.join("ship.dmi")).unwrap();
        assert_eq!(CaseCache::default().file(&ambiguous).unwrap(), exact);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn standalone_cache_refreshes_when_a_directory_is_replaced() {
        use std::fs;
        let root = std::env::temp_dir().join(format!("dm-case-refresh-{}", std::process::id()));
        let icons = root.join("icons");
        let raw = icons.join("sprite.dmi");
        fs::create_dir_all(&icons).unwrap();
        fs::write(icons.join("Sprite.dmi"), b"a").unwrap();
        assert_eq!(fix_case(&raw), icons.join("Sprite.dmi"));
        fs::rename(&icons, root.join("old")).unwrap();
        fs::create_dir(&icons).unwrap();
        fs::write(icons.join("SPRITE.DMI"), b"b").unwrap();
        assert_eq!(fix_case(&raw), icons.join("SPRITE.DMI"));
        fs::remove_dir_all(root).unwrap();
    }
}
