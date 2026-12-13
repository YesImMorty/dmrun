//! On-disk cache for static resources announced by one DreamDaemon endpoint.
//! Sessions import only the resource IDs in their own startup table.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use super::resources::{
    is_preloaded_kind, ICON, MAX_BROWSER_MEDIA, MAX_ICON, MAX_SOUND, SOUND, SOUND_EXTENSIONS,
};
use crate::byond_resources::update_content_id;

const MAX_BYTES: u64 = 1 << 30;

#[derive(Clone)]
pub(super) struct StaticCache {
    dir: PathBuf,
    last_live_prune: Arc<Mutex<Option<Instant>>>,
}

impl StaticCache {
    pub(super) fn for_upstream(upstream: &str) -> io::Result<Option<Self>> {
        let root = crate::settings::env_var_os("DMRUN_BRIDGE_CACHE_DIR")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                let os_cache = std::env::var_os(if cfg!(windows) {
                    "LOCALAPPDATA"
                } else {
                    "XDG_CACHE_HOME"
                })
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::home_dir().map(|home| home.join(".cache")))?;
                Some(os_cache.join("dmrun").join("bridge"))
            });
        let Some(root) = root else { return Ok(None) };
        let address = upstream
            .trim()
            .trim_start_matches("byond://")
            .to_ascii_lowercase();
        let namespace = format!("{:x}", Sha256::digest(address));
        Self::open(root.join("v1").join(namespace)).map(Some)
    }

    pub(super) fn open(dir: PathBuf) -> io::Result<Self> {
        let mut dirs = fs::DirBuilder::new();
        dirs.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dirs.mode(0o700);
        }
        dirs.create(&dir)?;
        Ok(Self { dir, last_live_prune: Arc::default() })
    }

    fn path(&self, (kind, id): (u8, u32)) -> PathBuf {
        self.dir.join(format!("{kind:02x}-{id:08x}"))
    }

    /// Restore to a private session directory. Opening and checking the bytes
    /// also handles a concurrently pruned or damaged cache entry as a miss.
    pub(super) fn restore(
        &self,
        key: (u8, u32),
        dir: &Path,
        bytes: &mut Vec<u8>,
    ) -> io::Result<Option<String>> {
        let mut file = match File::open(self.path(key)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut header = [0];
        file.read_exact(&mut header)?;
        let (limit, name) = match key.0 {
            ICON => (MAX_ICON, format!("{:08x}.dmi", key.1)),
            SOUND => {
                let Some(ext) = SOUND_EXTENSIONS.get(header[0] as usize) else {
                    return Ok(None);
                };
                (MAX_SOUND, format!("{:08x}.{ext}", key.1))
            }
            kind => (MAX_BROWSER_MEDIA, format!("{kind:02x}-{:08x}.bin", key.1)),
        };
        bytes.clear();
        file.take(limit as u64 + 1).read_to_end(bytes)?;
        if bytes.is_empty() || bytes.len() > limit || update_content_id(u32::MAX, bytes) != key.1 {
            return Ok(None);
        }
        fs::create_dir_all(dir)?;
        let mut staged = NamedTempFile::new_in(dir)?;
        staged.write_all(bytes)?;
        staged.persist(dir.join(&name))?;
        Ok(Some(name))
    }

    /// Publish only after the entire preload archive has passed validation.
    pub(super) fn store(
        &self,
        key: (u8, u32),
        source: &Path,
        bytes: &mut Vec<u8>,
    ) -> io::Result<bool> {
        bytes.clear();
        let ext = source
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        let header = if key.0 == SOUND {
            let Some(index) = SOUND_EXTENSIONS.iter().position(|&item| item == ext) else {
                return Ok(false);
            };
            index as u8
        } else {
            0
        };
        let limit = match key.0 {
            ICON => MAX_ICON,
            SOUND => MAX_SOUND,
            _ => MAX_BROWSER_MEDIA,
        };
        File::open(source)?
            .take(limit as u64 + 1)
            .read_to_end(bytes)?;
        if bytes.is_empty() || bytes.len() > limit || update_content_id(u32::MAX, bytes) != key.1 {
            return Ok(false);
        }
        let mut staged = NamedTempFile::new_in(&self.dir)?;
        staged.write_all(&[header])?;
        staged.write_all(bytes)?;
        staged.persist(self.path(key))?;
        Ok(true)
    }

    /// Keep the latest downloads per endpoint. Session copies are unaffected
    /// by pruning, including when a second gateway uses the same directory.
    pub(super) fn prune(&self) -> io::Result<()> {
        let mut entries = Vec::new();
        let mut size = 0;
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some((kind, id)) = name.to_str().and_then(|name| name.split_once('-')) else {
                continue;
            };
            if kind.len() != 2
                || !u8::from_str_radix(kind, 16).is_ok_and(is_preloaded_kind)
                || id.len() != 8
                || !id.bytes().all(|byte| byte.is_ascii_hexdigit())
                || !entry.file_type()?.is_file()
            {
                continue;
            }
            let meta = entry.metadata()?;
            size += meta.len();
            entries.push((meta.modified()?, meta.len(), entry.path()));
        }
        if size <= MAX_BYTES {
            return Ok(());
        }
        entries.sort_unstable();
        for (_, bytes, path) in entries {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            size -= bytes;
            if size <= MAX_BYTES {
                break;
            }
        }
        Ok(())
    }

    pub(super) fn prune_live(&self) {
        let mut last = self.last_live_prune.lock().unwrap();
        if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(30)) {
            *last = Some(Instant::now());
            drop(last);
            let _ = self.prune();
        }
    }
}
