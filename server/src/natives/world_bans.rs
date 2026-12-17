//! Durable world-scoped configuration and admission checks.
use super::lists::params_list;
use super::sticky_bans::{self, Priority, Subject, TickOrder};
use super::util::arg;
use crate::fast::HashMap;
use crate::interp::{RtError, RtResult, Vm};
use crate::value::Value;
use crate::world::ckey;
use rusqlite::{
    params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
};
use std::{collections::BTreeMap, net::IpAddr, path::Path};

const BAN_FILE: &str = "data/dmrun-bans.sqlite3";
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS rules (
        hub TEXT NOT NULL, name TEXT NOT NULL, account TEXT, raw TEXT NOT NULL,
        UNIQUE (hub, name)
    );
    CREATE INDEX IF NOT EXISTS rules_account ON rules(hub, account);
";

#[derive(Default)]
pub(super) struct WorldBans {
    db: Option<Connection>,
    order: TickOrder,
    // Modifiers such as session and time have separate lifetimes. Only
    // permanent and plain sticky rules currently participate in direct matches.
    transient: HashMap<(String, String), (String, String)>,
}

fn permanent(raw: &str) -> bool {
    let Value::List(fields) = params_list(raw) else {
        unreachable!()
    };
    let fields = fields.borrow();
    fields
        .assoc
        .get(&Value::str("type").key())
        .is_none_or(|v| !v.truthy() || matches!(v, Value::Text(s) if s.as_str() == "sticky"))
}

fn storage_error(error: impl std::fmt::Display) -> RtError {
    RtError {
        msg: format!("world ban configuration ({BAN_FILE}): {error}"),
        ..RtError::default()
    }
}

#[derive(Default)]
struct Matches {
    returned: Option<String>,
    updates: Vec<(String, String, [Option<Priority>; 3])>,
}

fn match_rules(
    db: &Transaction<'_>,
    hub: &str,
    subject: &Subject,
    order: &mut TickOrder,
) -> rusqlite::Result<Matches> {
    order.scope(hub, db.query_row("PRAGMA data_version", [], |r| r.get(0))?);
    // One statement gives us a consistent snapshot across all three lookups.
    let mut stmt = db.prepare_cached(
        "SELECT name, account, raw FROM rules WHERE rowid IN (
            SELECT rowid FROM rules WHERE hub=?1 AND account=?2
            UNION ALL SELECT rowid FROM rules WHERE hub=?1 AND name=?3
            UNION ALL SELECT rowid FROM rules WHERE hub=?1 AND instr(raw,'type=sticky')>0
         ) AND rowid=(SELECT MAX(alias.rowid) FROM rules alias
                      WHERE alias.hub=?1 AND alias.name=rules.name COLLATE NOCASE)
         ORDER BY rowid",
    )?;
    let mut rows = stmt.query(params![hub, subject.account, subject.address])?;
    let mut matches = Matches::default();
    let mut best: Option<Priority> = None;
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let primary = row.get::<_, Option<String>>(1)?.as_ref() == Some(&subject.account);
        let raw: String = row.get(2)?;
        if primary && name.eq_ignore_ascii_case(&subject.account) {
            // Stock's direct key lookup returns without learning on any row.
            return Ok(Matches {
                returned: Some(raw),
                updates: Vec::new(),
            });
        }
        let address_rule = subject.address.as_ref() == Some(&name);
        if let Some(hit) = sticky_bans::check(&raw, primary, address_rule, subject) {
            let priority = order.priority(&name, subject, &hit);
            if best.is_none_or(|prior| priority > prior) {
                matches.returned = Some(hit.rewrite.as_ref().unwrap_or(&raw).clone());
                best = Some(priority);
            }
            if let Some(updated) = hit.rewrite {
                matches.updates.push((name, updated, hit.learned));
            }
        }
    }
    Ok(matches)
}

impl WorldBans {
    pub(super) fn reset_after_standby(&mut self) {
        self.db = None;
        self.order = TickOrder::default();
    }

    // Reading an unconfigured or read-only game must not require a writable data directory.
    fn db(&mut self, root: &Path, create: bool) -> RtResult<Option<&Connection>> {
        if self.db.is_none() {
            if crate::standby::overlay_active() {
                let real_path = root.join(BAN_FILE);
                let real_exists = real_path.try_exists().map_err(storage_error)?;
                if !real_exists && !create {
                    return Ok(None);
                }
                let Some(staged) = crate::standby::overlay_write_path(Path::new(BAN_FILE)) else {
                    crate::standby::abort_standby("world.SetConfig:ban:overlay");
                };
                if !staged.try_exists().map_err(storage_error)? {
                    if real_exists {
                        std::fs::copy(&real_path, &staged).map_err(storage_error)?;
                    } else {
                        let conn = Connection::open(&staged).map_err(storage_error)?;
                        conn.execute_batch(SCHEMA).map_err(storage_error)?;
                    }
                }
                let conn = Connection::open_with_flags(&staged, OpenFlags::SQLITE_OPEN_READ_WRITE)
                    .map_err(storage_error)?;
                conn.execute_batch(
                    "CREATE INDEX IF NOT EXISTS rules_sticky ON rules(hub) WHERE instr(raw,'type=sticky')>0;
                     CREATE INDEX IF NOT EXISTS rules_spelling ON rules(hub,name COLLATE NOCASE)",
                )
                .map_err(storage_error)?;
                self.db = Some(conn);
                return Ok(self.db.as_ref());
            }
            let path = root.join(BAN_FILE);
            let exists = path.try_exists().map_err(storage_error)?;
            if !exists && !create {
                return Ok(None);
            }
            if !exists {
                // Publish an initialized database atomically. Another world can
                // start reading or create the same store while this one starts.
                let dir = path.parent().unwrap();
                std::fs::create_dir_all(dir).map_err(storage_error)?;
                let tmp = tempfile::NamedTempFile::new_in(dir).map_err(storage_error)?;
                let conn = Connection::open(tmp.path()).map_err(storage_error)?;
                conn.execute_batch(SCHEMA).map_err(storage_error)?;
                drop(conn);
                if let Err(e) = tmp.persist_noclobber(&path) {
                    if e.error.kind() != std::io::ErrorKind::AlreadyExists {
                        return Err(storage_error(e).into());
                    }
                }
            }
            let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)
                .or_else(|_| Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY))
                .map_err(storage_error)?;
            // Add the lookup index to the original database without replacing
            // its rows. A read-only legacy store can still answer queries.
            if let Err(e) = conn.execute_batch(
                "CREATE INDEX IF NOT EXISTS rules_sticky ON rules(hub) WHERE instr(raw,'type=sticky')>0;
                 CREATE INDEX IF NOT EXISTS rules_spelling ON rules(hub,name COLLATE NOCASE)",
            ) {
                if e.sqlite_error_code() != Some(rusqlite::ErrorCode::ReadOnly) {
                    return Err(storage_error(e).into());
                }
            }
            self.db = Some(conn);
        }
        Ok(self.db.as_ref())
    }

    fn set(&mut self, root: &Path, hub: String, name: String, raw: Option<String>) -> RtResult<()> {
        self.order = TickOrder::default();
        let durable = raw.as_deref().is_some_and(permanent);
        if let Some(db) = self.db(root, durable)? {
            if durable {
                let account = (name.parse::<IpAddr>().is_err())
                    .then(|| ckey(&name))
                    .filter(|s| !s.is_empty());
                // SetConfig replaces case variants at the end of configuration
                // order. Old databases can contain several such spellings.
                let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)
                    .map_err(storage_error)?;
                tx.execute(
                    "DELETE FROM rules WHERE hub=?1 AND name=?2 COLLATE NOCASE",
                    params![hub, name],
                )
                .map_err(storage_error)?;
                tx.execute(
                    "INSERT INTO rules(hub,name,account,raw) VALUES (?1,?2,?3,?4)",
                    params![hub, name, account, raw],
                )
                .map_err(storage_error)?;
                tx.commit().map_err(storage_error)?;
            } else {
                db.execute(
                    "DELETE FROM rules WHERE hub=?1 AND name=?2 COLLATE NOCASE",
                    params![hub, name],
                )
                .map_err(storage_error)?;
            }
        }
        let key = (hub, name.to_ascii_lowercase());
        if let Some(data) = raw.filter(|_| !durable) {
            self.transient.insert(key, (name, data));
        } else {
            self.transient.remove(&key);
        }
        Ok(())
    }

    fn get(&mut self, root: &Path, hub: String, name: Option<String>) -> RtResult<Value> {
        if let Some(name) = name {
            let raw: Option<String> = match self.db(root, false)? {
                Some(db) => db
                    .query_row(
                        "SELECT raw FROM rules WHERE hub=?1 AND name=?2 COLLATE NOCASE ORDER BY rowid DESC LIMIT 1",
                        params![hub, name],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(storage_error)?,
                None => None,
            };
            return Ok(raw
                .as_ref()
                .or_else(|| {
                    self.transient
                        .get(&(hub, name.to_ascii_lowercase()))
                        .map(|(_, raw)| raw)
                })
                .map(|s| Value::str(s))
                .unwrap_or(Value::Null));
        }
        let mut entries: BTreeMap<_, _> = self
            .transient
            .iter()
            .filter(|((h, _), _)| *h == hub)
            .map(|(_, entry)| entry.clone())
            .collect();
        if let Some(db) = self.db(root, false)? {
            let mut stmt = db
                .prepare_cached(
                    "SELECT name,raw FROM rules WHERE rowid IN (
                    SELECT max(rowid) FROM rules WHERE hub=?1 GROUP BY name COLLATE NOCASE)",
                )
                .map_err(storage_error)?;
            let rows = stmt
                .query_map([hub], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(storage_error)?;
            for row in rows {
                let (name, raw) = row.map_err(storage_error)?;
                entries.insert(name, raw);
            }
        }
        let value = Value::list(Vec::new());
        if let Value::List(list) = &value {
            let mut list = list.borrow_mut();
            for (name, raw) in entries {
                let key = Value::str(&name);
                list.assoc.insert(key.key(), Value::str(&raw));
                list.items.push(key);
            }
        }
        Ok(value)
    }

    fn check(&mut self, root: &Path, hub: &str, subject: &Subject) -> RtResult<Value> {
        self.db(root, false)?;
        let Some(db) = self.db.as_ref() else {
            return Ok(Value::Null);
        };
        let read = db.unchecked_transaction().map_err(storage_error)?;
        let mut matches =
            match_rules(&read, hub, subject, &mut self.order).map_err(storage_error)?;
        read.commit().map_err(storage_error)?;
        if !matches.updates.is_empty() {
            // Re-evaluate after acquiring the write lock: another world may
            // have learned, replaced or deleted one of these rules meanwhile.
            let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)
                .map_err(storage_error)?;
            matches = match_rules(&tx, hub, subject, &mut self.order).map_err(storage_error)?;
            for (name, raw, _) in &matches.updates {
                tx.execute(
                    "UPDATE rules SET raw=?3 WHERE hub=?1 AND name=?2",
                    params![hub, name, raw],
                )
                .map_err(storage_error)?;
            }
            tx.commit().map_err(storage_error)?;
            for (name, _, learned) in matches.updates {
                self.order.remember(&name, subject, learned);
            }
        }
        Ok(matches
            .returned
            .as_deref()
            .map(params_list)
            .unwrap_or(Value::Null))
    }
}

impl Vm {
    fn ban_hub(&self) -> Option<String> {
        let hub = self.obj(self.world)?.vars.get(&self.syms, "hub")?;
        hub.truthy().then(|| self.flat(hub).to_string())
    }

    pub(super) fn get_world_ban(&mut self, args: &[Value]) -> RtResult<Value> {
        let Some(hub) = self.ban_hub() else {
            return Ok(Value::Null);
        };
        let name = args
            .get(1)
            .filter(|v| !matches!(v, Value::Null))
            .map(|v| self.flat(v).to_string());
        self.ext.world_bans.get(&self.rsc_root, hub, name)
    }

    pub(crate) fn reset_world_bans_after_standby(&mut self) {
        self.ext.world_bans.reset_after_standby();
    }

    pub(super) fn set_world_ban(&mut self, args: &[Value]) -> RtResult<()> {
        let Some(hub) = self.ban_hub() else {
            return Ok(());
        };
        let name = self.flat(&arg(args, 1)).to_string();
        let value = args
            .get(2)
            .filter(|v| !matches!(v, Value::Null))
            .map(|v| self.flat(v).to_string());
        self.ext.world_bans.set(&self.rsc_root, hub, name, value)
    }

    pub(super) fn check_world_ban(&mut self, args: &[Value]) -> RtResult<Value> {
        let Some(hub) = self.ban_hub() else {
            return Ok(Value::Null);
        };
        let subject = Subject::new(
            &self.flat(&arg(args, 0)),
            &self.flat(&arg(args, 1)),
            &self.flat(&arg(args, 2)),
        );
        let bans = &mut self.ext.world_bans;
        if bans.order.tick != self.tick_count {
            bans.order = TickOrder::default();
            bans.order.tick = self.tick_count;
        }
        bans.check(&self.rsc_root, &hub, &subject)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_associations_survive_reopen_and_stay_with_the_configured_rule() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = root.join(BAN_FILE);
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        // An existing durability-only database. The first open must preserve
        // both hubs and the original row IDs while adding the partial index.
        let db = Connection::open(&file).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        for hub in ["HubA", "HubB"] {
            db.execute(
                "INSERT INTO rules(hub,name,account,raw) VALUES (?1,'A.B','ab','type=sticky')",
                [hub],
            )
            .unwrap();
        }
        drop(db);
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for (ip, id) in [("192.0.2.1", "101"), ("192.0.2.2", "102")] {
                let barrier = &barrier;
                scope.spawn(move || {
                    let mut store = WorldBans::default();
                    barrier.wait();
                    assert!(store
                        .check(root, "HubA", &Subject::new("Ab", ip, id))
                        .unwrap()
                        .truthy());
                });
            }
        });
        let mut store = WorldBans::default();
        let db = store.db(root, false).unwrap().unwrap();
        let indexed: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_index_list('rules') WHERE name='rules_sticky' AND partial=1)", [], |r| r.get(0)).unwrap();
        assert!(indexed);
        for (ip, id) in [
            ("192.0.2.1", ""),
            ("192.0.2.2", ""),
            ("", "101"),
            ("", "102"),
        ] {
            let peer = Subject::new("Other", ip, id);
            assert!(!store.check(root, "HubB", &peer).unwrap().truthy());
            // A different key per identifier keeps this assertion independent
            // of any new keys learned by the preceding checks.
            let probe = Subject::new(&format!("Probe{ip}{id}"), ip, id);
            assert!(store.check(root, "HubA", &probe).unwrap().truthy());
        }
        store.set(root, "HubA".into(), "A.B".into(), None).unwrap();
        assert!(!store
            .check(root, "HubA", &Subject::new("Ab", "192.0.2.1", "102"))
            .unwrap()
            .truthy());
        assert!(store
            .check(root, "HubB", &Subject::new("Ab", "", ""))
            .unwrap()
            .truthy());
    }

    #[test]
    fn ipv6_literal_rules_keep_their_exact_address_text() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = WorldBans::default();
        let ip = "2001:0db8::1";
        store
            .set(
                dir.path(),
                "Hub".into(),
                ip.into(),
                Some("reason=direct".into()),
            )
            .unwrap();
        assert!(store
            .check(dir.path(), "Hub", &Subject::new("Fixture", ip, ""))
            .unwrap()
            .truthy());
        assert!(!store
            .check(
                dir.path(),
                "Hub",
                &Subject::new("Fixture", "2001:db8::1", "")
            )
            .unwrap()
            .truthy());
    }

    #[test]
    fn simultaneous_worlds_see_committed_writes_and_removals() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let barrier = std::sync::Barrier::new(2);
        let [mut first, mut second] = std::thread::scope(|scope| {
            let writers = ["Anna", "Ben"].map(|name| {
                let barrier = &barrier;
                scope.spawn(move || {
                    let mut store = WorldBans::default();
                    barrier.wait();
                    store
                        .set(root, "Hub".into(), name.into(), Some("reason=test".into()))
                        .unwrap();
                    store
                })
            });
            writers.map(|writer| writer.join().unwrap())
        });
        assert!(first
            .check(root, "Hub", &Subject::new("Ben", "", ""))
            .unwrap()
            .truthy());
        assert!(second
            .check(root, "Hub", &Subject::new("Anna", "", ""))
            .unwrap()
            .truthy());
        second.set(root, "Hub".into(), "Ben".into(), None).unwrap();
        assert!(!first
            .check(root, "Hub", &Subject::new("Ben", "", ""))
            .unwrap()
            .truthy());
    }

    #[test]
    fn damaged_store_reports_an_error_and_preserves_its_contents() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut store = WorldBans::default();
        assert!(!store
            .check(root, "Hub", &Subject::new("test", "", ""))
            .unwrap()
            .truthy());
        let file = root.join(BAN_FILE);
        assert!(!file.exists());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"invalid").unwrap();
        assert!(store
            .check(root, "Hub", &Subject::new("test", "", ""))
            .is_err());
        assert!(store
            .set(
                root,
                "Hub".into(),
                "Test".into(),
                Some("reason=test".into())
            )
            .is_err());
        assert_eq!(std::fs::read(file).unwrap(), b"invalid");
    }
}
