//! Shared iconforge cache access for spritesheets and greyscale icons.

use iconforge::core::{gags, image_cache};
use crate::fast::{HashMap, HashSet};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, RwLock, TryLockError, Weak};

static ICONFORGE: RwLock<()> = RwLock::new(());
static CONFIGS: LazyLock<Mutex<Configs>> = LazyLock::new(|| Mutex::new(Configs::new(
    crate::settings::env_var("DMRUN_ICONFORGE_CACHE_MB").ok().and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(32).saturating_mul(1024 * 1024)
)));

fn clear_images() {
    image_cache::icon_cache_clear();
    image_cache::image_cache_clear();
}

// IconForge uses its private transformed-image map as scratch between the
// parallel transform and assembly phases. Release it after the last sheet
// finishes, including on unwind. The job result lives in the VM's channel.
struct FinishSheet;
impl Drop for FinishSheet {
    fn drop(&mut self) { let _ = cleanup(); }
}

pub(crate) fn with_cache<T>(run: impl FnOnce() -> T) -> T {
    let _finish = FinishSheet;
    let _guard = ICONFORGE.read().unwrap_or_else(|e| e.into_inner());
    run()
}

pub(crate) fn cleanup() -> &'static str {
    let _guard = match ICONFORGE.try_write() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(error)) => error.into_inner(),
        Err(TryLockError::WouldBlock) => return "Skipped, cache in use",
    };
    clear_images();
    "Ok"
}

struct Recipe {
    json: String,
    references: Vec<String>,
    // A loaded config must survive replacement or deletion of its input.
    source: Arc<Vec<u8>>,
    fingerprint: [u8; 32],
    cost: usize,
    accessed: Option<u64>,
}

struct Configs {
    recipes: HashMap<String, Recipe>,
    sources: HashMap<[u8; 32], Weak<Vec<u8>>>,
    recent: BTreeMap<u64, String>,
    clock: u64,
    bytes: usize,
    limit: usize,
}

fn references(node: &serde_json::Value, out: &mut Vec<String>) {
    match node {
        serde_json::Value::Array(nodes) => {
            for node in nodes { references(node, out); }
        }
        serde_json::Value::Object(fields) if fields.get("type").and_then(|s| s.as_str()) == Some("reference") => {
            if let Some(name) = fields.get("reference_type").and_then(|s| s.as_str()) {
                if !out.iter().any(|s| s == name) { out.push(name.to_owned()); }
            }
        }
        _ => {}
    }
}

fn stage(bytes: &[u8]) -> Result<tempfile::NamedTempFile, String> {
    let mut f = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    f.write_all(bytes).map_err(|e| e.to_string())?;
    Ok(f)
}

impl Configs {
    fn new(limit: usize) -> Self {
        Self { recipes: HashMap::default(), sources: HashMap::default(), recent: BTreeMap::new(),
            clock: 0, bytes: 0, limit }
    }

    fn touch(&mut self, name: &str) {
        let r = self.recipes.get_mut(name).unwrap();
        self.clock += 1;
        if let Some(old) = r.accessed.replace(self.clock) { self.recent.remove(&old); }
        else { self.bytes += r.cost; }
        self.recent.insert(self.clock, name.to_owned());
    }

    fn load(&mut self, name: &str, json: &str, icon: &str) -> Result<String, String> {
        let path = image_cache::ICON_ROOT.join(icon);
        // Let the upstream parser produce its normal errors (including JSON
        // validation before path lookup). Publish the recipe only on success.
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                image_cache::icon_cache_clear();
                // Preserve upstream JSON validation and its path diagnostics.
                return Err(gags::load_gags_config(name, json, icon).err()
                    .map_or_else(|| error.to_string(), |e| e.to_string()));
            }
        };
        // Decode the exact bytes retained by the recipe, even if the original
        // file is replaced concurrently. Keep the public error's original path.
        let snapshot = stage(&bytes)?;
        let staged = snapshot.path().to_string_lossy();
        let ok = gags::load_gags_config(name, json, &staged)
            .map_err(|e| e.to_string().replace(staged.as_ref(), icon))?;
        let decoded = image_cache::filepath_to_dmi(&staged)?;
        let cost = decoded.states.iter().flat_map(|s| &s.images).map(|im| im.as_raw().capacity()).sum();
        let digest = Sha256::digest(&bytes).into();
        let mut hash = Sha256::new();
        hash.update(digest);
        hash.update(json.as_bytes());
        let fingerprint = hash.finalize().into();
        let source = self.sources.get(&digest).and_then(Weak::upgrade).unwrap_or_else(|| {
            let source = Arc::new(bytes);
            self.sources.insert(digest, Arc::downgrade(&source));
            source
        });
        let mut refs = Vec::new();
        if let Ok(serde_json::Value::Object(fields)) = serde_json::from_str(json) {
            for state in fields.values() { references(state, &mut refs); }
        }
        if let Some(old) = self.recipes.remove(name) {
            if let Some(stamp) = old.accessed {
                self.recent.remove(&stamp);
                self.bytes -= old.cost;
            }
        }
        self.recipes.insert(name.to_owned(), Recipe {
            json: json.to_owned(), references: refs, source, fingerprint, cost, accessed: None,
        });
        self.touch(name);
        Ok(ok)
    }

    // Reference layers resolve names at render time. A child reloaded since
    // its parent's registration must select a different persistent output.
    fn render_key(&self, root: &str, colors: &str) -> Option<String> {
        static SCHEMA: LazyLock<[u8; 32]> = LazyLock::new(|| {
            let mut h = Sha256::new();
            h.update(include_bytes!("gags.rs"));
            h.update(include_bytes!("../../Cargo.lock"));
            h.finalize().into()
        });
        let mut inputs = BTreeMap::new();
        let mut todo = vec![root];
        while let Some(name) = todo.pop() {
            if inputs.contains_key(name) { continue; }
            let recipe = self.recipes.get(name)?;
            inputs.insert(name, recipe.fingerprint);
            todo.extend(recipe.references.iter().map(String::as_str));
        }
        let mut h = Sha256::new();
        h.update(*SCHEMA);
        for text in [root, colors] {
            h.update((text.len() as u64).to_le_bytes());
            h.update(text.as_bytes());
        }
        for (name, digest) in inputs {
            h.update((name.len() as u64).to_le_bytes());
            h.update(name.as_bytes());
            h.update(digest);
        }
        Some(format!("{:x}", h.finalize()))
    }

    fn activate(&mut self, name: &str) -> Result<(), String> {
        let mut todo = vec![name.to_owned()];
        let mut seen = HashSet::default();
        let mut visits = Vec::new();
        while let Some(name) = todo.pop() {
            if !seen.insert(name.clone()) { continue; }
            // Unknown reference errors belong to upstream's per-state renderer.
            let Some(recipe) = self.recipes.get(&name) else { continue };
            todo.extend(recipe.references.iter().cloned());
            visits.push(name);
        }

        let parked: Vec<_> = visits.iter().filter(|n| self.recipes[*n].accessed.is_none()).collect();
        // The source bytes were snapshotted at registration. Decode independent
        // DMI descriptions and pixels concurrently when restoring a hierarchy.
        // Only the owner publishes configs; preserve visitation and LRU order.
        let mut staged = if parked.len() > 1 {
            use rayon::prelude::*;
            parked.par_iter().map(|name| {
                let f = stage(&self.recipes[*name].source)?;
                image_cache::filepath_to_dmi(&f.path().to_string_lossy())?;
                Ok(f)
            }).collect::<Vec<Result<_, String>>>().into_iter()
        } else { Vec::new().into_iter() };
        for name in visits {
            let recipe = &self.recipes[&name];
            if recipe.accessed.is_none() {
                let file = staged.next().unwrap_or_else(|| stage(&recipe.source))?;
                gags::load_gags_config(&name, &recipe.json, &file.path().to_string_lossy()).map_err(|e| e.to_string())?;
            }
            self.touch(&name);
        }
        Ok(())
    }

    fn trim(&mut self, empty: &str) -> Result<(), String> {
        if self.bytes <= self.limit { return Ok(()); }
        // The dependency has no remove-config API. Replace the private Arc
        // with one shared, empty DMI. The real recipe remains in this registry.
        while self.bytes > self.limit {
            let (&stamp, name) = self.recent.first_key_value().unwrap();
            gags::load_gags_config(name, "{}", empty).map_err(|e| e.to_string())?;
            let r = self.recipes.get_mut(name).unwrap();
            r.accessed = None;
            self.bytes -= r.cost;
            self.recent.remove(&stamp);
        }
        self.sources.retain(|_, s| s.strong_count() != 0);
        Ok(())
    }
}

// No other job may use a parked config or race the upstream cache clears.
// Restore the idle budget on successful calls, errors and upstream panics.
fn with_configs(empty: &str, run: impl FnOnce(&mut Configs) -> Result<String, String>) -> String {
    let _exclusive = ICONFORGE.write().unwrap_or_else(|e| e.into_inner());
    let mut configs = CONFIGS.lock().unwrap_or_else(|e| e.into_inner());
    // Prime the zero-pixel replacement before any change to the resident set.
    if let Err(error) = image_cache::filepath_to_dmi(empty) { return error; }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut configs)));
    let trim = configs.trim(empty);
    clear_images();
    static REPORT: LazyLock<bool> = LazyLock::new(|| crate::settings::env_var_os("DMRUN_ICONFORGE_CACHE_STATS").is_some());
    if *REPORT {
        eprintln!("[iconforge-cache] configs={} resident_configs={} pixel_bytes={} limit={}",
            configs.recipes.len(), configs.recent.len(), configs.bytes, configs.limit);
    }
    match result {
        Ok(result) => trim.and(result).unwrap_or_else(|e| e),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

#[derive(Clone, Default)]
pub struct Gags {
    empty: Arc<std::sync::OnceLock<tempfile::TempPath>>,
    pub(crate) cache_dir: Option<Arc<Path>>,
}

impl Gags {
    fn with_configs(&self, run: impl FnOnce(&mut Configs) -> Result<String, String>) -> String {
        if self.empty.get().is_none() {
            let empty = crate::icons::Icon { w: 1, h: 1, states: Vec::new() };
            let staged = crate::icons::encode_dmi(&empty).and_then(|png| stage(&png));
            let file = match staged { Ok(file) => file, Err(error) => return error };
            let _ = self.empty.set(file.into_temp_path());
        }
        with_configs(&self.empty.get().unwrap().to_string_lossy(), run)
    }

    pub fn load_config(&self, config: &str, json: &str, icon: &str) -> String {
        self.with_configs(|configs| configs.load(config, json, icon))
    }

    pub fn render_to_dmi(&self, config: &str, colors: &str, output: &str) -> String {
        self.with_configs(|configs| {
            let cache = self.cache_dir.as_ref().and_then(|dir|
                configs.render_key(config, colors).map(|key| dir.join(key)));
            self.render(configs, config, colors, Path::new(output), cache.as_deref())
        })
    }

    fn render(&self, configs: &mut Configs, config: &str, colors: &str, output: &Path, cache: Option<&Path>) -> Result<String, String> {
        // Generate on the same filesystem and publish atomically, so a reader or
        // a second job targeting the same output never sees a partial DMI.
        let parent = output.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let staging = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
        let staged = staging.path().join("output.dmi");
        if let Some(bytes) = cache.and_then(read_render) {
            std::fs::write(&staged, bytes).map_err(|e| e.to_string())?;
            std::fs::rename(staged, output).map_err(|e| e.to_string())?;
            return Ok("OK".into());
        }
        configs.activate(config)?;
        let result = gags::gags(config, colors, &staged.to_string_lossy()).map_err(|e| e.to_string())?;
        if let Some(path) = cache { let _ = save_render(path, &staged); }
        std::fs::rename(staged, output).map_err(|e| e.to_string())?;
        Ok(result)
    }
}

// Keep the checksum in the same atomic record as the pixels. Never link a
// cache inode to the public output: DM code is allowed to modify that file.
fn read_render(path: &Path) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut expected = [0; 32];
    file.read_exact(&mut expected).ok()?;
    let mut bytes = Vec::new();
    file.take(dm::dmi::MAX_PNG_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= dm::dmi::MAX_PNG_BYTES && Sha256::digest(&bytes)[..] == expected).then_some(bytes)
}

fn save_render(path: &Path, staged: &Path) -> std::io::Result<()> {
    let bytes = dm::dmi::read_png(staged)?;
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&Sha256::digest(&bytes))?;
    file.write_all(&bytes)?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
pub(crate) const TEST_CONFIG: &str = r#"{"painted":[{"type":"icon_state","icon_state":"white","blend_mode":"overlay","color_ids":[1]}]}"#;

#[cfg(test)]
pub(crate) fn write_test_icon(path: &Path) {
    use crate::icons::{write_dmi, Icon, Sprite};
    let mut sprite = Sprite::empty(2, 2);
    sprite.map_pixels(|_| lodepng::RGBA::new(255, 255, 255, 255));
    write_dmi(path, &Icon { w: 2, h: 2, states: vec![("white".into(), sprite)] }).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iconforge_cleanup_skips_active_cache_users() {
        with_cache(|| assert_eq!(cleanup(), "Skipped, cache in use"));
    }

    #[test]
    fn gags_applies_runtime_multiply_tint() {
        use crate::icons::{self, Blend};
        let root = tempfile::tempdir().unwrap();
        let config = root.path().to_str().unwrap();
        let source = root.path().join("base.dmi");
        write_test_icon(&source);
        let gags = Gags::default();
        assert_eq!(gags.load_config(config, TEST_CONFIG, source.to_str().unwrap()), "OK");
        let output = root.path().join("nested/output.dmi");
        let output = output.to_str().unwrap();
        assert_eq!(gags.render_to_dmi(config, "#6080a0", output), "OK");
        let base = icons::load(source.to_str().unwrap()).unwrap();
        let rendered = icons::load(output).unwrap();
        let tint = icons::parse_color("#6080a0").unwrap();
        let mode = Blend::from_name("multiply").unwrap();
        let expected = icons::blend_color(base.state("white").unwrap().at(0, 0)[0], tint, mode);
        assert_eq!(rendered.state("painted").unwrap().at(0, 0)[0], expected);
    }

    #[test]
    fn evicted_reference_uses_the_loaded_pixels_after_source_deletion() {
        let gags = Gags::default();
        let root = tempfile::tempdir().unwrap();
        let icon = root.path().join("base.dmi");
        write_test_icon(&icon);
        let base = root.path().join("child").to_string_lossy().into_owned();
        let parent = root.path().join("parent").to_string_lossy().into_owned();
        let json = serde_json::json!({"ref": [{"type":"reference","reference_type":base,
            "icon_state":"painted","blend_mode":"overlay"}]}).to_string();
        let before = root.path().join("before.dmi");
        let after = root.path().join("after.dmi");
        assert_eq!(gags.load_config(&base, TEST_CONFIG, icon.to_str().unwrap()), "OK");
        assert_eq!(gags.load_config(&parent, &json, icon.to_str().unwrap()), "OK");
        assert_eq!(gags.render_to_dmi(&parent, "#6080a0", before.to_str().unwrap()), "OK");
        std::fs::remove_file(icon).unwrap();
        assert_eq!(gags.with_configs(|configs| {
            let limit = configs.limit;
            configs.limit = 0;
            let result = configs.trim(&gags.empty.get().unwrap().to_string_lossy());
            configs.limit = limit;
            result?;
            assert_eq!(configs.bytes, 0);
            Ok(String::new())
        }), "");
        assert_eq!(gags.render_to_dmi(&parent, "#6080a0", after.to_str().unwrap()), "OK");
        assert_eq!(std::fs::read(before).unwrap(), std::fs::read(after).unwrap());
    }

    #[test]
    fn disk_render_tracks_child_recipe_and_repairs_damaged_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let gags = Gags { cache_dir: Some(cache.clone().into()), ..Default::default() };
        let src = dir.path().join("base.dmi");
        write_test_icon(&src);
        let src = src.to_str().unwrap();
        let child = format!("{}/child", dir.path().display());
        let parent = format!("{}/parent", dir.path().display());
        let json = serde_json::json!({"ref": [{"type":"reference","reference_type":child,
            "icon_state":"painted","blend_mode":"overlay"}]}).to_string();
        assert_eq!(gags.load_config(&child, TEST_CONFIG, src), "OK");
        assert_eq!(gags.load_config(&parent, &json, src), "OK");
        let output = dir.path().join("result.dmi");
        let render = || {
            assert_eq!(gags.render_to_dmi(&parent, "#6080a0", output.to_str().unwrap()), "OK");
            std::fs::read(&output).unwrap()
        };
        let cold = render();
        let record = cache.read_dir().unwrap().next().unwrap().unwrap().path();
        std::fs::write(&output, b"changed by game").unwrap();
        assert_eq!(render(), cold);
        std::fs::write(&record, b"incomplete").unwrap();
        assert_eq!(render(), cold);
        assert_eq!(read_render(&record).unwrap(), cold);
        let changed = TEST_CONFIG.replace("[1]", r##"["#ff0000"]"##);
        assert_eq!(gags.load_config(&child, &changed, src), "OK");
        assert_ne!(render(), cold);
        assert_eq!(cache.read_dir().unwrap().count(), 2);
    }

    #[test]
    fn gags_reports_stock_missing_config_error_and_leaves_no_output() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().to_str().unwrap();
        let path = root.path().join("generated.dmi");
        let output = path.to_str().unwrap();
        assert_eq!(Gags::default().render_to_dmi(config, "#123456", output), format!(
            "IconForge error: Provided config_path {config} has not been loaded by iconforge_load_gags_config!"
        ));
        assert!(!path.exists());
        assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
    }
}
