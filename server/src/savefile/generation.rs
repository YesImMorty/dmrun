//! Optimistic concurrency for path-backed text saves. The writer owns the
//! generation, not a particular DM handle. Clones in queued, in-flight and
//! failed writes keep the same guard until a successful fdel.
use super::*;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Stamp {
    size: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
    #[cfg(windows)]
    identity: (u32, u64, u64, u64),
}

impl Stamp {
    fn new(file: &File) -> io::Result<Self> {
        let meta = file.metadata()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        if !meta.is_file() {
            return Err(io::Error::other("expected regular text savefile"));
        }
        Ok(Self {
            size: meta.len(),
            modified: meta.modified()?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
            #[cfg(windows)]
            identity: dmrun_core::cached_file::win32::stamp(file)?,
        })
    }
}

pub(super) fn read(path: &Path) -> io::Result<(Vec<u8>, Option<Stamp>)> {
    let (mut file, len) = match crate::net::open_regular(path) {
        Ok(Some(opened)) => opened,
        Ok(None) => return Err(io::Error::other("expected regular savefile")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), None)),
        Err(e) => return Err(e),
    };
    if len > MAX_SAVE_BYTES as u64 {
        return Err(io::Error::other("savefile exceeds size limit"));
    }
    let start = Stamp::new(&file)?;
    let mut data = vec![0; len as usize];
    file.read_exact(&mut data)?;
    if start.size != len || Stamp::new(&file)? != start {
        return Err(io::Error::other("savefile changed while reading"));
    }
    Ok((data, Some(start)))
}

struct Generation {
    digest: [u8; 32],
    stamp: Option<Stamp>,
}

#[derive(Default)]
pub(super) struct Guard(Mutex<Option<Generation>>);

#[cfg(test)]
thread_local! { static RECHECKS: Cell<usize> = const { Cell::new(0) }; }

fn changed(path: &Path) -> io::Error {
    io::Error::other(format!(
        "text savefile changed externally: {}",
        path.display()
    ))
}

impl Generation {
    fn verify(&mut self, file: &mut File, path: &Path) -> io::Result<()> {
        let stamp = Stamp::new(file)?;
        // A normal tick never reads the old contents. An editor changing
        // timestamps or a byte-for-byte restore need not block a valid save.
        if self.stamp != Some(stamp) {
            #[cfg(test)]
            RECHECKS.set(RECHECKS.get() + 1);
            let mut hash = Sha256::new();
            if stamp.size > MAX_SAVE_BYTES as u64
                || io::copy(&mut file.take(stamp.size), &mut hash)? != stamp.size
                || <[u8; 32]>::from(hash.finalize()) != self.digest
            {
                return Err(changed(path));
            }
            self.stamp = Some(stamp);
        }
        let named = path.symlink_metadata()?;
        #[cfg(unix)]
        let same = {
            use std::os::unix::fs::MetadataExt;
            (named.dev(), named.ino(), named.ctime(), named.ctime_nsec()) == stamp.identity
                && named.len() == stamp.size && named.modified()? == stamp.modified
        };
        #[cfg(windows)]
        let same = Stamp::new(&File::open(path)?)? == stamp;
        if !named.is_file() || !same {
            return Err(changed(path));
        }
        Ok(())
    }
}

impl Guard {
    pub(super) fn opened(bytes: &[u8], stamp: Option<Stamp>) -> Arc<Self> {
        let generation = stamp.map(|stamp| Generation {
            digest: Sha256::digest(bytes).into(),
            stamp: Some(stamp),
        });
        Arc::new(Self(Mutex::new(generation)))
    }

    pub(super) fn verify_sync(&self, file: &mut File, path: &Path) -> io::Result<()> {
        self.0
            .lock()
            .unwrap()
            .as_mut()
            .ok_or_else(|| changed(path))?
            .verify(file, path)
    }

    pub(super) fn commit(&self, path: &Path, bytes: &[u8], durable: bool) -> io::Result<()> {
        self.publish(path, bytes, durable, |_dir| {
            #[cfg(unix)]
            File::open(_dir)?.sync_all()?;
            Ok(())
        })
    }

    fn publish(
        &self,
        path: &Path,
        bytes: &[u8],
        durable: bool,
        sync_dir: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut generation = self.0.lock().unwrap();
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        if generation.is_none() {
            std::fs::create_dir_all(dir)?;
        }
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        if let Ok(m) = path.symlink_metadata() {
            if !m.is_file() {
                return Err(changed(path));
            }
            temp.as_file().set_permissions(m.permissions())?;
        }
        temp.write_all(bytes)?;
        let digest = Sha256::digest(bytes).into();
        if durable {
            temp.as_file().sync_all()?;
        }
        snapshot::require_unpaired(path)?;
        let file = if let Some(expected) = generation.as_mut() {
            let mut old = match crate::net::open_regular(path) {
                Ok(Some((file, _))) => file,
                Ok(None) => return Err(changed(path)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(changed(path)),
                Err(e) => return Err(e),
            };
            // Unix DMRun writers cooperate via the current inode. Check
            // the name after locking in case a previous writer replaced it.
            #[cfg(unix)]
            old.try_lock()
                .map_err(|e| io::Error::other(format!("savefile busy: {e}")))?;
            expected.verify(&mut old, path)?;
            #[cfg(not(unix))]
            drop(old);
            temp.persist(path).map_err(|e| e.error)?
        } else {
            temp.persist_noclobber(path).map_err(|e| {
                if e.error.kind() == io::ErrorKind::AlreadyExists {
                    changed(path)
                } else {
                    e.error
                }
            })?
        };
        // Rename succeeded, regardless of subsequent metadata or sync errors.
        // Stamp the published descriptor, not a possibly swapped path.
        *generation = Some(Generation {
            digest,
            stamp: Stamp::new(&file).ok(),
        });
        if durable {
            sync_dir(dir)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn world(root: &Path) -> Vm {
        Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            root.into(),
            Default::default(),
        )
    }

    #[test]
    fn unchanged_writes_skip_reads_and_external_restores_cannot_be_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("user.sav");
        let guard = Guard::default();
        let a = format!("{MARKER}\nvalue = 1\n").into_bytes();
        let b = format!("{MARKER}\nvalue = 2\n").into_bytes();
        RECHECKS.set(0);
        for i in 0..64 {
            guard
                .commit(&file, if i % 2 == 0 { &a } else { &b }, i == 0)
                .unwrap();
        }
        assert_eq!(RECHECKS.get(), 0);
        let other = Guard::default();
        assert!(other.commit(&file, &a, true).is_err());
        crate::persistence::replace(&file, &a).unwrap();
        assert!(guard.commit(&file, &b, false).is_err());
        assert_eq!(fs::read(&file).unwrap(), a);
        crate::persistence::replace(&file, &b).unwrap();
        guard.commit(&file, &a, false).unwrap();
        #[cfg(unix)]
        assert_eq!(RECHECKS.get(), 2);
        fs::remove_file(&file).unwrap();
        assert!(guard.commit(&file, &b, false).is_err());
        assert!(!file.exists());
    }

    #[test]
    fn first_publication_and_failed_directory_sync_have_correct_owners() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("new/tree/shard/user.sav");
        let opened_first = Guard::default();
        let other = Guard::default();
        let a = format!("{MARKER}\nslot = 4\n").into_bytes();
        let b = format!("{MARKER}\nslot = 5\n").into_bytes();
        other.commit(&path, &b, false).unwrap();
        assert!(opened_first.commit(&path, &a, true).is_err());
        assert_eq!(fs::read(&path).unwrap(), b);
        let fail = |_: &Path| Err(io::Error::other("directory sync fault"));
        let e = other.publish(&path, &a, true, fail).unwrap_err();
        assert_eq!(e.to_string(), "directory sync fault");
        assert_eq!(fs::read(&path).unwrap(), a);
        other.commit(&path, &a, true).unwrap();
        other.publish(&path, &b, true, fail).unwrap_err();
        crate::persistence::replace(&path, &a).unwrap();
        assert!(other.commit(&path, &b, true).is_err());
        assert_eq!(fs::read(&path).unwrap(), a);
    }

    #[test]
    fn retry_replaces_an_older_unsynced_generation_after_handle_turnover() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("writer.sav");
        let mut vm = world(tmp.path());
        let arg = Value::str(path.to_str().unwrap());
        let id = ObjId(122);
        vm.savefile_open(id, std::slice::from_ref(&arg)).unwrap();
        vm.savefile_write(id, Some("v"), &Value::Num(1.)).unwrap();
        vm.savefile_closed(id);
        vm.ext.sf.io_flush_path(&path);
        let first = fs::read(&path).unwrap();
        vm.savefile_open(id, std::slice::from_ref(&arg)).unwrap();
        let external = format!("{MARKER}\nv = 2\n").into_bytes();
        crate::persistence::replace(&path, &external).unwrap();
        vm.savefile_write(id, Some("v"), &Value::Num(3.)).unwrap();
        vm.savefile_closed(id);
        vm.ext.sf.io_flush_path(&path);
        assert!(vm.flush_savefiles(true).is_err());
        assert_eq!(fs::read(&path).unwrap(), external);
        crate::persistence::replace(&path, &first).unwrap();
        vm.flush_savefiles(true).unwrap();
        vm.flush_savefiles(true).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("v = 3"));
    }

    #[test]
    fn pending_and_in_flight_handles_join_the_writer_generation() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("queue.sav");
        let mut vm = world(tmp.path());
        let io = AsyncIo {
            shared: Arc::new((Mutex::new(IoState::default()), Condvar::new())),
            worker: Some(std::thread::spawn(|| {})),
        };
        let shared = io.shared.clone();
        assert!(vm.ext.sf.io.set(io).is_ok());
        let arg = Value::str(path.to_str().unwrap());
        for n in 1..=2 {
            let id = ObjId(100 + n);
            vm.savefile_open(id, std::slice::from_ref(&arg)).unwrap();
            if n == 2 {
                assert_eq!(
                    vm.savefile_read(id, Some("score")).unwrap().as_num(),
                    Some(1.)
                );
            }
            vm.savefile_write(id, Some("score"), &Value::Num(n as f32))
                .unwrap();
            vm.savefile_closed(id);
        }
        let key = canonical_io_key(&path);
        let current = {
            let mut st = shared.0.lock().unwrap();
            assert_eq!(st.save_order.pop_front(), Some(key.clone()));
            assert!(st.save_order.is_empty());
            let save = st.save_pending.remove(&key).unwrap();
            st.save_in_flight.insert(
                key.clone(),
                (save.seq, save.bytes.clone(), save.guard.clone()),
            );
            save
        };
        let id = ObjId(104);
        vm.savefile_open(id, std::slice::from_ref(&arg)).unwrap();
        assert_eq!(
            vm.savefile_read(id, Some("score")).unwrap().as_num(),
            Some(2.)
        );
        vm.savefile_write(id, Some("score"), &Value::Num(3.))
            .unwrap();
        vm.savefile_closed(id);
        let latest = {
            let mut st = shared.0.lock().unwrap();
            st.save_in_flight.clear();
            st.save_order.clear();
            st.save_pending.remove(&key).unwrap()
        };
        persist_bytes(&path, &current.bytes, false, current.guard.as_ref()).unwrap();
        persist_bytes(&path, &latest.bytes, true, latest.guard.as_ref()).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("score = 3"));
    }

    #[test]
    fn restore_conflicts_survive_failed_reopens_and_allow_explicit_deletion() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("shard");
        let path = dir.join("test.sav");
        let arg = Value::str(path.to_str().unwrap());
        let mut vm = world(tmp.path());
        let id = ObjId(130);
        vm.savefile_open(id, std::slice::from_ref(&arg)).unwrap();
        vm.savefile_write(id, Some("v"), &Value::Num(1.)).unwrap();
        vm.flush_savefiles(false).unwrap();
        vm.ext.sf.io_flush_path(&path);
        let first = fs::read(&path).unwrap();
        let external = format!("{MARKER}\nv = 2\n").into_bytes();
        crate::persistence::replace(&path, &external).unwrap();
        assert!(vm.flush_savefiles(true).is_err());
        assert!(
            vm.flush_savefiles(true).is_err(),
            "must retain sync failure"
        );
        vm.savefile_write(id, Some("v"), &Value::Num(3.)).unwrap();
        vm.savefile_closed(id);
        vm.ext.sf.io_flush_path(&path);
        assert!(vm.flush_savefiles(true).is_err());
        vm.savefile_open(id, std::slice::from_ref(&arg)).unwrap();
        assert_eq!(vm.savefile_read(id, Some("v")).unwrap().as_num(), Some(3.));
        vm.savefile_write(id, Some("v"), &Value::Num(4.)).unwrap();
        assert!(vm.flush_savefiles(true).is_err());
        assert_eq!(fs::read(&path).unwrap(), external);
        crate::persistence::replace(&path, &first).unwrap();
        vm.flush_savefiles(true).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("v = 4"));
        for target in [&path, &dir] {
            assert!(vm.ext.sf.io_delete(target));
            vm.savefile_write(id, Some("v"), &Value::Num(7.)).unwrap();
            vm.flush_savefiles(true).unwrap();
            assert!(fs::read_to_string(&path).unwrap().contains("v = 7"));
        }
    }
}
