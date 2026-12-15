//! Linux Studio and ops/role-release.py share a workspace flock protocol.
//! Windows uses LockFileEx on sidecars keyed by volume and directory ID.
use std::{io, path::Path, process::Command};

const INHERITED: &str = "DMRUN_STUDIO_WORKSPACE_FDS";

#[must_use]
pub struct WorkspaceLock {
    #[cfg(target_os = "linux")]
    files: Vec<std::fs::File>,
    #[cfg(windows)]
    locks: win::Locks,
    parent_only: bool,
}

/// Exclude all other managed users of this directory and nested workspaces.
pub fn lock_workspace(path: &Path) -> io::Result<WorkspaceLock> {
    acquire(path, false, false)
}

/// Hold shared locks up to the nearest existing parent while making a new
/// empty checkout directory. Lock the checkout itself before writing into it.
pub fn lock_workspace_parent(path: &Path) -> io::Result<WorkspaceLock> {
    acquire(path, true, false)
}

/// Called only by a Studio child, before writing anything into its checkout.
/// Old supervisors do not pass descriptors, so acquire the lock ourselves.
pub fn inherit_workspace(path: &Path) -> io::Result<WorkspaceLock> {
    acquire(path, false, true)
}

impl WorkspaceLock {
    pub fn verify(&self, path: &Path) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        linux::verify(&self.files, path)?;
        #[cfg(windows)]
        self.locks.verify(path)?;
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = path;
        Ok(())
    }

    pub fn pass_to(&self, cmd: &mut Command) -> io::Result<()> {
        if self.parent_only {
            return Err(io::Error::other("cannot pass a parent-only reservation"));
        }
        cmd.env_remove(INHERITED);
        #[cfg(windows)]
        cmd.env(INHERITED, &self.locks.identity);
        #[cfg(target_os = "linux")]
        linux::pass_to(&self.files, cmd)?;
        Ok(())
    }
}

fn acquire(path: &Path, parent_only: bool, inherit: bool) -> io::Result<WorkspaceLock> {
    #[cfg(not(target_os = "linux"))]
    let _ = (path, inherit);
    let lock = WorkspaceLock {
        #[cfg(target_os = "linux")]
        files: linux::acquire(path, parent_only, inherit)?,
        #[cfg(windows)]
        locks: win::acquire(path, parent_only, inherit)?,
        parent_only,
    };
    lock.verify(path)?;
    Ok(lock)
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    };

    fn verify_directory(file: &File, path: &Path) -> io::Result<()> {
        let held = file.metadata()?;
        let expected = path.symlink_metadata()?;
        if !expected.is_dir() || held.dev() != expected.dev() || held.ino() != expected.ino() {
            return Err(io::Error::other("managed workspace directory changed"));
        }
        // The role runner sets this attribute before a persistent launch.
        // Git cannot accidentally replace or remove it on a branch switch.
        // SAFETY: the descriptor is live, the name is static and NUL terminated.
        // A null buffer with size zero queries existence without reading data.
        let size = unsafe {
            libc::fgetxattr(
                file.as_raw_fd(),
                c"user.dmrun.role_review".as_ptr(),
                std::ptr::null_mut(),
                0,
            )
        };
        if size >= 0 {
            return Err(io::Error::other(
                "managed workspace requires role storage review",
            ));
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::ENODATA | libc::EOPNOTSUPP) => Ok(()),
            _ => Err(error),
        }
    }

    pub(super) fn verify(files: &[File], path: &Path) -> io::Result<()> {
        let resolved = path.canonicalize()?;
        if resolved.ancestors().count() != files.len() {
            return Err(io::Error::other("managed workspace ancestry changed"));
        }
        for (file, dir) in files.iter().zip(resolved.ancestors()) {
            verify_directory(file, dir)?;
        }
        Ok(())
    }

    pub(super) fn acquire(path: &Path, parent_only: bool, inherit: bool) -> io::Result<Vec<File>> {
        let resolved = path.canonicalize()?;
        let inherited = if inherit {
            std::env::var_os(INHERITED)
        } else {
            None
        };
        let mut fds = inherited
            .as_ref()
            .map(|raw| {
                raw.to_str()
                    .ok_or_else(|| io::Error::other("invalid workspace descriptors"))
            })
            .transpose()?
            .map(|s| s.split(','));
        let mut files = Vec::new();
        for dir in resolved.ancestors() {
            let file = if let Some(fds) = &mut fds {
                let fd = fds
                    .next()
                    .and_then(|s| s.parse::<i32>().ok())
                    .filter(|v| *v >= 3)
                    .ok_or_else(|| io::Error::other("missing workspace descriptor"))?;
                // SAFETY: fcntl checks even untrusted numbers. Only take ownership
                // of the new descriptor; keep the original inheritable for Reboot.
                let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
                if copy < 0 {
                    return Err(io::Error::last_os_error());
                }
                // SAFETY: successful F_DUPFD_CLOEXEC returned an owned descriptor.
                let file = unsafe { File::from_raw_fd(copy) };
                verify_directory(&file, dir)?;
                file
            } else {
                OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                    .open(dir)?
            };
            super::super::try_lock(&file, parent_only || !files.is_empty())
                .map_err(|e| io::Error::new(e.kind(), format!("managed workspace busy: {e}")))?;
            files.push(file);
        }
        if fds.is_some_and(|mut fds| fds.next().is_some()) {
            return Err(io::Error::other("unexpected workspace descriptors"));
        }
        Ok(files)
    }

    pub(super) fn pass_to(files: &[File], cmd: &mut Command) -> io::Result<()> {
        // The Command owns duplicates so even a delayed spawn cannot inherit
        // stale fd numbers. Do not clear CLOEXEC in the multithreaded parent.
        let owned = files
            .iter()
            .map(File::try_clone)
            .collect::<io::Result<Vec<_>>>()?;
        cmd.env(
            INHERITED,
            owned
                .iter()
                .map(|f| f.as_raw_fd().to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
        // SAFETY: child side uses only async-signal-safe fcntl and errno.
        unsafe {
            cmd.pre_exec(move || {
                for file in &owned {
                    if libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::process::Stdio;

    #[test]
    fn excludes_aliases_and_nested_workspaces_without_blocking_siblings() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("world");
        let nested = path.join("nested");
        let sibling = root.path().join("sibling");
        let alias = root.path().join("alias");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir(&sibling).unwrap();
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        let held = lock_workspace(&path).unwrap();
        assert!(lock_workspace(&alias).is_err());
        assert!(lock_workspace(&nested).is_err());
        assert!(lock_workspace_parent(&path).is_err());
        assert!(lock_workspace(root.path()).is_err());
        let parent = lock_workspace_parent(root.path()).unwrap();
        assert!(parent.pass_to(&mut Command::new("unused")).is_err());
        let _sibling = lock_workspace(&sibling).unwrap();
        held.verify(&alias).unwrap();
        fs::rename(&path, root.path().join("moved")).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(held.verify(&path).is_err());
    }

    #[test]
    fn descriptor_handoff_survives_supervisor_exit() {
        const CHILD: &str = "DMRUN_TEST_WORKSPACE_HANDOFF";
        if let Some(path) = std::env::var_os(CHILD) {
            let mut ready = [0];
            std::io::stdin().read_exact(&mut ready).unwrap();
            assert_eq!(ready, [1]);
            let path = Path::new(&path);
            assert!(inherit_workspace(&path.join("other")).is_err());
            let held = inherit_workspace(path).unwrap();
            held.verify(path).unwrap();
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("other")).unwrap();
        let held = lock_workspace(dir.path()).unwrap();
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "deployment::workspace::tests::descriptor_handoff_survives_supervisor_exit",
        ])
        .env(CHILD, dir.path())
        .stdin(Stdio::piped());
        held.pass_to(&mut cmd).unwrap();
        let mut child = cmd.spawn().unwrap();
        drop(cmd);
        drop(held);
        assert!(lock_workspace(dir.path()).is_err());
        child.stdin.take().unwrap().write_all(&[1]).unwrap();
        assert!(child.wait().unwrap().success());
        let _reused = lock_workspace(dir.path()).unwrap();
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;

    pub(super) struct Locks {
        pub(super) identity: String,
        _files: Vec<File>,
    }

    fn ids(path: &Path) -> io::Result<Vec<String>> {
        path.canonicalize()?.ancestors().map(|dir| {
            let directory = File::options().read(true).access_mode(0x80)
                .custom_flags(0x02000000).open(dir)?; // BACKUP_SEMANTICS
            let (volume, index, ..) = crate::cached_file::win32::stamp(&directory)?;
            Ok(format!("{volume:x}-{index:x}"))
        }).collect()
    }

    impl Locks {
        pub(super) fn verify(&self, path: &Path) -> io::Result<()> {
            if self.identity != ids(path)?.join(",") {
                return Err(io::Error::other("managed workspace ancestry changed"));
            }
            Ok(())
        }
    }

    pub(super) fn acquire(path: &Path, parent_only: bool, inherit: bool) -> io::Result<Locks> {
        let ids = ids(path)?;
        let identity = ids.join(",");
        let parent = inherit && std::env::var_os(INHERITED).is_some();
        if parent && std::env::var(INHERITED).as_deref() != Ok(identity.as_str()) {
            return Err(io::Error::other("managed checkout changed before launch"));
        }
        let base = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir).join("dmrun/workspace-locks");
        std::fs::create_dir_all(&base)?;
        let mut files = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            // File::try_lock[_shared] uses LockFileEx. Deny delete sharing.
            let open = |suffix: &str| File::options().read(true).write(true).create(true)
                .truncate(false).share_mode(3).open(base.join(format!("{id}.{suffix}")));
            let shared = parent_only || i != 0;
            // The supervisor keeps the primary lock while the child holds a
            // second one. Check both before granting a new reservation.
            if !parent {
                let file = open("studio")?;
                super::super::try_lock(&file, shared)?;
                files.push(file);
            }
            let child = open("world")?;
            super::super::try_lock(&child, shared)?;
            if inherit { files.push(child); }
        }
        Ok(Locks { identity, _files: files })
    }
}

#[cfg(all(test, windows))]
#[test]
fn windows_workspace_locks_exclude_nested_paths_and_release_on_drop() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("world");
    let nested = path.join("nested");
    let sibling = root.path().join("sibling");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::create_dir(&sibling).unwrap();
    let held = lock_workspace(&path).unwrap();
    assert!(lock_workspace(&path).is_err());
    assert!(lock_workspace(&nested).is_err());
    assert!(lock_workspace(root.path()).is_err());
    let _other = lock_workspace(&sibling).unwrap();
    held.verify(&path).unwrap();
    drop(held);
    let _next = lock_workspace(&nested).unwrap();
}
