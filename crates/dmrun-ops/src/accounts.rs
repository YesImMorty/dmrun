//! Player names on this server. BYOND keys are accounts on byond.com; here the
//! first browser to play under a name gets a secret token for it, and later
//! logins under that name must present the token. Stored as SHA-256 hashes in
//! `data/dmrun-accounts.json` under the game directory.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const MAX_NAME_BYTES: usize = 24 * 4;
const TOKEN_LEN: usize = 32;
const MAX_ACCOUNTS_BYTES: usize = 32 << 20;

pub fn valid_token(token: &str) -> bool {
    token.is_empty() || (token.len() == TOKEN_LEN && token.bytes().all(|b| b.is_ascii_hexdigit()))
}

struct AsyncSync {
    shared: Arc<(Mutex<(Option<PathBuf>, bool)>, Condvar)>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl AsyncSync {
    fn spawn() -> Self {
        let shared = Arc::new((Mutex::new((None::<PathBuf>, false)), Condvar::new()));
        let bg = shared.clone();
        let worker = std::thread::Builder::new()
            .name("dmrun-acct-sync".into())
            .spawn(move || {
                let (lock, cond) = &*bg;
                loop {
                    let path = {
                        let mut st = lock.lock().unwrap();
                        loop {
                            if let Some(p) = st.0.take() {
                                break Some(p);
                            }
                            if st.1 {
                                break None;
                            }
                            st = cond.wait(st).unwrap();
                        }
                    };
                    let Some(path) = path else { return };
                    if let Ok(file) = std::fs::File::open(&path) {
                        let _ = file.sync_all();
                        #[cfg(unix)]
                        if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                            if let Ok(d) = std::fs::File::open(dir) {
                                let _ = d.sync_all();
                            }
                        }
                    }
                }
            })
            .ok();
        Self { shared, worker }
    }

    fn schedule(&self, path: &Path) {
        if self.worker.is_none() {
            if let Ok(file) = std::fs::File::open(path) {
                let _ = file.sync_all();
            }
            return;
        }
        let (lock, cond) = &*self.shared;
        let mut st = lock.lock().unwrap();
        st.0 = Some(path.to_path_buf());
        cond.notify_one();
    }
}

impl Drop for AsyncSync {
    fn drop(&mut self) {
        let (lock, cond) = &*self.shared;
        lock.lock().unwrap().1 = true;
        cond.notify_all();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

pub struct Accounts {
    path: PathBuf,
    /// ckey -> hex SHA-256 of its token.
    hashes: HashMap<String, String>,
    sync: OnceLock<AsyncSync>,
}

pub enum Claim {
    /// The token matches the name.
    Known,
    /// A name nobody had: the new token for the client to keep.
    New(String),
    /// The name belongs to someone else.
    Taken,
}

fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Accounts {
    pub fn open(dir: &Path) -> io::Result<Self> {
        Self::load(dir.join("dmrun-accounts.json"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn load(path: PathBuf) -> io::Result<Self> {
        let hashes = match dmrun_core::cached_file::CachedFile::from(path.clone())
            .read_vec(MAX_ACCOUNTS_BYTES)
        {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => HashMap::new(),
            Err(error) => return Err(error),
        };
        Ok(Accounts {
            path,
            hashes,
            sync: OnceLock::new(),
        })
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.hashes.keys()
    }

    pub fn matches_existing(&self, ckey: &str, token: &str) -> Option<bool> {
        self.hashes.get(ckey).map(|saved| {
            token.len() == TOKEN_LEN
                && valid_token(token)
                && bool::from(saved.as_bytes().ct_eq(hash(token).as_bytes()))
        })
    }

    pub fn claim(&mut self, ckey: &str, token: &str) -> io::Result<Claim> {
        if ckey.is_empty() || ckey.len() > MAX_NAME_BYTES || ckey.chars().any(char::is_control) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid account name",
            ));
        }
        if let Some(matches) = self.matches_existing(ckey, token) {
            return Ok(if matches { Claim::Known } else { Claim::Taken });
        }
        if !valid_token(token) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid account token",
            ));
        }
        let token: String = (0..TOKEN_LEN / 8)
            .map(|_| format!("{:08x}", rand::random::<u32>()))
            .collect();
        self.hashes.insert(ckey.to_string(), hash(&token));
        // Atomically persist before handing out the credential so read-after-write
        // and error rollback stay strict, while coalesced fsync runs off-tick.
        let result = serde_json::to_vec_pretty(&self.hashes)
            .map_err(io::Error::other)
            .and_then(|bytes| {
                if bytes.len() > MAX_ACCOUNTS_BYTES {
                    return Err(io::Error::other("account database exceeds size limit"));
                }
                dmrun_core::persistence::replace_atomic_fast(&self.path, &bytes)
            });
        if let Err(error) = result {
            self.hashes.remove(ckey);
            return Err(error);
        }
        self.sync.get_or_init(AsyncSync::spawn).schedule(&self.path);
        Ok(Claim::New(token))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_claim_owns_the_name() {
        let dir = std::env::temp_dir().join(format!("dmrun-accounts-{}", std::process::id()));
        let mut a = Accounts::open(&dir).unwrap();
        let path = a.path().to_owned();
        assert_eq!(path, dir.join("dmrun-accounts.json"));
        let Claim::New(token) = a.claim("ann", "").unwrap() else {
            panic!("new name")
        };
        assert!(matches!(a.claim("ann", &token).unwrap(), Claim::Known));
        assert!(matches!(a.claim("ann", "guess").unwrap(), Claim::Taken));
        assert!(matches!(a.claim("ann", "").unwrap(), Claim::Taken));
        // Saved: a restarted server still knows the owner.
        let mut b = Accounts::open(&dir).unwrap();
        assert_eq!(b.path(), path);
        assert!(matches!(b.claim("ann", &token).unwrap(), Claim::Known));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn credentials_reject_bad_lengths_without_rewriting_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.json");
        let mut accounts = Accounts::load(path.clone()).unwrap();
        for name in ["", "a\0b", &"x".repeat(MAX_NAME_BYTES + 1)] {
            assert!(accounts.claim(name, "").is_err());
        }
        assert!(accounts
            .claim("already", &"a".repeat(TOKEN_LEN + 1))
            .is_err());
        assert!(!path.exists());
        let Claim::New(token) = accounts.claim("你好", "").unwrap() else {
            panic!("new account")
        };
        assert_eq!(accounts.matches_existing("你好", &token), Some(true));
        for token in [
            format!("{token}0"),
            format!(" {token}"),
            format!("{token}-"),
        ] {
            assert_eq!(accounts.matches_existing("你好", &token), Some(false));
        }
    }

    #[test]
    fn unreadable_database_and_failed_claim_do_not_grant_ownership() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.json");
        std::fs::write(&path, b"{").unwrap();
        assert!(Accounts::load(path.clone()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{");
        std::fs::remove_file(&path).unwrap();
        let mut accounts = Accounts::load(path.clone()).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(accounts.claim("ann", "").is_err());
        assert!(!accounts.hashes.contains_key("ann"));
        std::fs::remove_dir(path).unwrap();
        assert!(matches!(accounts.claim("ann", "").unwrap(), Claim::New(_)));
    }
}
