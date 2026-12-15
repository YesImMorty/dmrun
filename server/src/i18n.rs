//! Per-locale catalogs. Keys are the template text the engine itself derived
//! from the string literal — no extraction pass, no hashes, no reverse lookup.

use crate::fast::HashMap;
use std::path::Path;

use std::borrow::Cow;
use crate::text::{strip_markers, AtomSnap, IMPROPER, PROPER};

// Both DM article markers start with EE in UTF-8. Most names, including
// ordinary Han text, can skip decoding code points altogether.
fn has_article_marker(text: &str) -> bool {
    text.as_bytes().contains(&0xee) && text.contains([IMPROPER, PROPER])
}

pub fn display_name<'a>(catalog: Option<&'a Catalog>, path: &str, name: &'a str, initial: &str) -> Cow<'a, str> {
    let bare = || if has_article_marker(name) { Cow::Owned(strip_markers(name)) } else { Cow::Borrowed(name) };
    let Some(cat) = catalog.filter(|_| name == initial) else { return bare() };
    if let Some(translated) = cat.names.get(path) { return Cow::Borrowed(translated); }
    let bare = bare();
    cat.text.get(bare.as_ref()).map(|s| Cow::Borrowed(s.as_str())).unwrap_or(bare)
}

#[derive(Clone)]
pub struct Catalog {
    id: std::num::NonZeroU64,
    text: HashMap<String, String>,
    names: HashMap<String, String>,
}

impl Default for Catalog {
    fn default() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("catalog generation overflow");
        Self { id: std::num::NonZeroU64::new(id).unwrap(), text: HashMap::default(), names: HashMap::default() }
    }
}

impl Catalog {
    pub(crate) fn id(&self) -> std::num::NonZeroU64 { self.id }

    pub fn text(&self, key: &str) -> Option<&str> {
        if let Some(t) = self.text.get(key) {
            return Some(t);
        }
        if has_article_marker(key) {
            return self.text.get(&strip_markers(key)).map(|s| s.as_str());
        }
        None
    }

    /// Display name of an embedded atom. A name that differs from the type's
    /// initial name is an identity (player name, renamed pet) and is shown as is.
    pub fn atom_name(&self, s: &AtomSnap) -> String {
        display_name(Some(self), s.type_path, &s.name, &s.initial_name).into_owned()
    }
}

pub fn load_dir(dir: &Path) -> HashMap<String, Catalog> {
    let mut out = HashMap::default();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(locale) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        let cat = match parse_file(&path, false) {
            Ok(Some(cat)) => cat,
            Ok(None) => continue,
            Err(e) => { eprintln!("[i18n] {}: {e}", path.display()); continue; }
        };
        eprintln!("[i18n] {locale}: {} texts, {} names", cat.text.len(), cat.names.len());
        out.insert(locale.to_string(), cat);
    }
    out
}

/// A removed locale falls back to source strings. A malformed replacement
/// returns an error so the running world can retain its last good catalog.
pub(crate) fn read_catalog(path: &Path) -> anyhow::Result<Option<Catalog>> {
    parse_file(path, true)
}

fn parse_file(path: &Path, strict: bool) -> anyhow::Result<Option<Catalog>> {
    let bytes = match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let data: serde_json::Value = serde_json::from_slice(&bytes)?;
    anyhow::ensure!(!strict || data.is_object(), "expected a catalog object");
    let entries = |field: &str| -> anyhow::Result<HashMap<String, String>> {
        let mut out = HashMap::default();
        if let Some(values) = data.get(field) {
            if let Some(object) = values.as_object() {
                for (key, value) in object {
                    if let Some(value) = value.as_str() {
                        out.insert(key.clone(), value.to_owned());
                    } else if strict {
                        anyhow::bail!("expected a string at {field}.{key}");
                    }
                }
            } else if strict {
                anyhow::bail!("expected an object at {field}");
            }
        }
        Ok(out)
    };
    Ok(Some(Catalog { text: entries("text")?, names: entries("names")?, ..Catalog::default() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localized_names_keep_the_type_and_identity_rules() {
        let mut catalog = Catalog::default();
        catalog.names.insert("/door".into(), "风门".into());
        catalog.text.insert("Outer Window".into(), "外侧窗户".into());
        let marked = format!("{IMPROPER}Outer Window");
        assert_eq!(display_name(Some(&catalog), "/door", &marked, &marked), "风门");
        assert_eq!(display_name(Some(&catalog), "/obj", &marked, &marked), "外侧窗户");
        assert_eq!(catalog.text(&marked), Some("外侧窗户"));
        assert_eq!(display_name(Some(&catalog), "/door", &marked, "windoor"), "Outer Window");
        for name in ["普通窗户", "Outer Window", "\u{e000}外"] {
            assert!(matches!(display_name(None, "/obj", name, name), Cow::Borrowed(n) if n == name));
        }
    }
}
