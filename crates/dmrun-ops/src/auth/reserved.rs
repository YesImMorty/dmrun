use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::PathBuf,
    sync::Mutex,
    time::SystemTime,
};

pub(super) struct ReservedKeys {
    path: PathBuf,
    snapshot: Mutex<Snapshot>,
}

struct Snapshot {
    modified: SystemTime,
    keys: HashSet<String>,
}

impl Snapshot {
    fn read(mut file: File) -> io::Result<Self> {
        let modified = file.metadata()?.modified()?;
        let mut contents = String::new();
        file.read_to_string(&mut contents)?;
        if file.metadata()?.modified()? != modified {
            return Err(io::Error::other("reserved keys changed during read"));
        }
        let keys = contents
            .lines()
            .map(|line| line.split('#').next().unwrap_or("").trim())
            .map(dmrun_core::keys::ckey)
            .filter(|key| !key.is_empty())
            .collect();
        Ok(Self { modified, keys })
    }
}

impl ReservedKeys {
    pub(super) fn open(path: PathBuf) -> io::Result<Self> {
        let snapshot = Snapshot::read(File::open(&path)?)?;
        Ok(Self {
            path,
            snapshot: Mutex::new(snapshot),
        })
    }

    pub(super) fn contains(&self, ckey: &str) -> bool {
        let mut snapshot = self.snapshot.lock().unwrap();
        if fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .is_ok_and(|modified| modified != snapshot.modified)
        {
            if let Ok(updated) = File::open(&self.path).and_then(Snapshot::read) {
                *snapshot = updated;
            }
        }
        snapshot.keys.contains(ckey)
    }
}
