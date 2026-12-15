//! Portable archive names and same-directory, atomic output publication.
use anyhow::{ensure, Context, Result};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const IO_SIZE: usize = 128 * 1024;

pub(crate) fn validate_path(raw: &str) -> Result<()> {
    // Apply the same rules on Unix, including NTFS streams and DOS devices.
    for part in raw.split('/') {
        let stem = part.split('.').next().unwrap().trim_end();
        let device = matches!(
            stem.to_ascii_uppercase().as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || stem
            .get(..3)
            .is_some_and(|s| s.eq_ignore_ascii_case("com") || s.eq_ignore_ascii_case("lpt"))
            && matches!(
                &stem[3..],
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            );
        ensure!(
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !device
                && !part.chars().any(|c| c < ' ' || r#"\:*?"<>|"#.contains(c)),
            "unsafe archive entry path: {raw:?}"
        );
    }
    Ok(())
}

fn check_directory(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_dir() && !meta.is_symlink(),
        "unsafe extraction directory {}",
        path.display()
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "reparse point in extraction path {}",
            path.display()
        );
    }
    Ok(())
}

pub(crate) fn extraction_path(root: &Path, name: &str) -> Result<PathBuf> {
    validate_path(name)?;
    check_directory(root)?;
    let mut dest = root.to_owned();
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
        dest.push(part);
        if parts.peek().is_some() {
            match fs::create_dir(&dest) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e.into()),
                _ => check_directory(&dest)?,
            }
        }
    }
    Ok(dest)
}

// Drop the handle before rename/removal, including on Windows and error paths.
pub(crate) struct PendingFile(PathBuf);

impl PendingFile {
    pub(crate) fn create(dest: &Path) -> Result<(Self, File)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        if let Ok(meta) = fs::symlink_metadata(dest) {
            ensure!(
                meta.is_file() && !meta.is_symlink(),
                "unsafe output {}",
                dest.display()
            );
        }
        loop {
            let seq = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = dest.with_file_name(format!(".dmrun-{}-{seq}.tmp", std::process::id()));
            if path == dest {
                continue;
            }
            match File::create_new(&path) {
                Ok(file) => return Ok((Self(path), file)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(e)
                        .with_context(|| format!("creating output for {}", dest.display()))
                }
            }
        }
    }

    pub(crate) fn publish(mut self, dest: &Path) -> Result<()> {
        fs::rename(&self.0, dest).with_context(|| format!("publishing {}", dest.display()))?;
        self.0.clear();
        Ok(())
    }
}

impl Drop for PendingFile {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.0);
        }
    }
}
