//! Host checks run once, before loading the world or opening network sockets.
use std::path::Path;

pub fn startup(root: &Path, args: &[String]) -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: getrlimit writes to a live rlimit value.
        if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } == 0 && limit.rlim_cur < 4096 {
            eprintln!("[net] warning: open file limit (RLIMIT_NOFILE={}) is low for large worlds; raise LimitNOFILE=65536 in systemd", limit.rlim_cur);
        }
    }
    if let Some(i) = args.iter().position(|s| s == "--prune-icons-days") {
        let days: u32 = args.get(i + 1).and_then(|n| n.parse().ok()).filter(|n| *n > 0)
            .ok_or_else(|| anyhow::anyhow!("--prune-icons-days requires a positive integer"))?;
        #[cfg(any(unix, windows))]
        {
            use std::time::{SystemTime, UNIX_EPOCH};
            let cutoff = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64 - i64::from(days) * 86400;
            let removed = prune(root, cutoff)?;
            eprintln!("[rsc] pruned {removed} generated icons older than {days} days");
        }
        #[cfg(not(any(unix, windows)))]
        { let _ = (root, days); anyhow::bail!("--prune-icons-days requires Unix"); }
    }
    Ok(())
}

#[cfg(unix)]
fn prune(root: &Path, cutoff: i64) -> std::io::Result<usize> {
    use rustix::fs::{open, openat, statat, unlinkat, AtFlags, Dir, FileType, Mode, OFlags};
    use rustix::io::Errno;
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let mut directory = open(root, flags, Mode::empty())?;
    for part in ["data", "dmrun-rsc"] {
        directory = match openat(&directory, part, flags, Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => return Ok(0),
            Err(error) => return Err(error.into()),
        };
    }
    let mut count = 0;
    for entry in Dir::read_from(&directory)? {
        let entry = entry?;
        let name = entry.file_name();
        if !name.to_str().is_ok_and(dmrun_core::media_path::generated_icon) { continue; }
        let info = match statat(&directory, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => continue,
            result => result?,
        };
        if FileType::from_raw_mode(info.st_mode) == FileType::RegularFile && info.st_mtime < cutoff {
            match unlinkat(&directory, name, AtFlags::empty()) {
                Ok(()) => count += 1,
                Err(Errno::NOENT) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok(count)
}

#[cfg(windows)]
fn prune(root: &Path, cutoff: i64) -> std::io::Result<usize> {
    use std::{fs, io, os::windows::fs::{MetadataExt, OpenOptionsExt}, time::UNIX_EPOCH};
    let mut dir = root.to_owned();
    let mut guards = Vec::new();
    for component in ["data", "dmrun-rsc"] {
        dir.push(component);
        // Pin both directories without delete sharing and refuse junctions too.
        let handle = match fs::File::options().read(true).share_mode(3)
            .custom_flags(0x02000000 | 0x00200000).open(&dir) {
            Ok(handle) => handle,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let meta = handle.metadata()?;
        if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 { return Ok(0); }
        guards.push(handle);
    }
    let mut count = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_name().to_str().is_some_and(dmrun_core::media_path::generated_icon) { continue; }
        let meta = entry.metadata()?;
        if !meta.is_file() || meta.file_attributes() & 0x400 != 0 { continue; }
        let modified = meta.modified()?;
        let last = modified.max(meta.accessed().unwrap_or(modified));
        if last.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64 >= cutoff { continue; }
        match fs::remove_file(entry.path()) {
            Ok(()) => count += 1,
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
    }
    Ok(count)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink, time::UNIX_EPOCH};
    #[test]
    fn prune_only_old_regular_generated_icons_and_never_traverse_directory_links() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let dir = root.path().join("data/dmrun-rsc");
        fs::create_dir_all(&dir).unwrap();
        let name = |n| format!("icon-{n:032x}.dmi");
        for n in 0..2 {
            let file = fs::File::create(dir.join(name(n))).unwrap();
            if n == 0 { file.set_modified(UNIX_EPOCH).unwrap(); }
        }
        fs::write(dir.join("custom.dmi"), "keep").unwrap();
        symlink(dir.join(name(0)), dir.join(name(2))).unwrap();
        assert_eq!(prune(root.path(), 1000).unwrap(), 1);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        symlink(root.path().join("data"), outside.path().join("data")).unwrap();
        assert_eq!(prune(outside.path(), i64::MAX).unwrap(), 0);
        assert!(dir.join(name(1)).exists());
    }
}
