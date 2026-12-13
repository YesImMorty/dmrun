//! Replace an on-disk snapshot only after its contents have been written.
use std::fs;
use std::io::{self, Write};
use std::path::Path;

/// Atomically replace `path` with `bytes`, calling `sync_all()` on both the
/// temporary file and parent directory for full crash durability.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    if let Ok(previous) = fs::metadata(path) {
        temporary
            .as_file()
            .set_permissions(previous.permissions())?;
    }
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    Ok(())
}

/// Atomically replace `path` with `bytes` without synchronous `fsync`, so
/// readers never observe a partial write while avoiding main-thread disk stalls.
pub fn replace_atomic_fast(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    if let Ok(previous) = fs::metadata(path) {
        temporary
            .as_file()
            .set_permissions(previous.permissions())?;
    }
    temporary.write_all(bytes)?;
    temporary.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_replace_and_fast_replace_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub/state.json");
        replace(&file, br#"{"v":1}"#).unwrap();
        assert_eq!(fs::read(&file).unwrap(), br#"{"v":1}"#);
        replace_atomic_fast(&file, br#"{"v":2}"#).unwrap();
        assert_eq!(fs::read(&file).unwrap(), br#"{"v":2}"#);
    }
}
