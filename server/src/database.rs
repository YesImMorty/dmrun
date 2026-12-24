//! BYOND's /database (SQLite) and /database/query.
//!
//! A query collects SQL text and `?` parameters with Add() (or New()), runs
//! with Execute(db), and keeps all result rows; NextRow() steps through them.
//! Columns are numbered from 1, as in BYOND (tests/diff/database.dme).

use rusqlite::types::Value as Sql;

use crate::interp::{err, sym, RtResult, Vm};
use crate::value::{ObjId, Value};

#[derive(Default)]
pub struct Query {
    text: String,
    params: Vec<Sql>,
    columns: Vec<String>,
    rows: Vec<Vec<Sql>>,
    /// Index of the current row; None before the first NextRow().
    cursor: Option<usize>,
    affected: i64,
    error: Option<(i32, String)>,
    /// Text added after a run starts a new query (BYOND clears it).
    ran: bool,
}

#[derive(Default)]
pub struct Databases {
    pub open: crate::fast::HashMap<ObjId, rusqlite::Connection>,
    pub errors: crate::fast::HashMap<ObjId, (i32, String)>,
    pub queries: crate::fast::HashMap<ObjId, Query>,
}

fn to_sql(vm: &Vm, v: &Value) -> Sql {
    match v {
        Value::Null => Sql::Null,
        Value::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => Sql::Integer(*n as i64),
        Value::Num(n) => Sql::Real(*n as f64),
        Value::Resource(r) => vm.read_resource(r).map(Sql::Blob).unwrap_or(Sql::Null),
        v => Sql::Text(vm.flat(v).to_string()),
    }
}

fn from_sql(v: &Sql) -> Value {
    match v {
        Sql::Null => Value::Null,
        Sql::Integer(i) => Value::Num(*i as f32),
        Sql::Real(f) => Value::Num(*f as f32),
        Sql::Text(t) => Value::str(t),
        Sql::Blob(b) => Value::str(&String::from_utf8_lossy(b)),
    }
}

fn sql_error(e: &rusqlite::Error) -> (i32, String) {
    match e {
        rusqlite::Error::SqliteFailure(f, msg) => (f.extended_code & 0xff, msg.clone().unwrap_or_else(|| e.to_string())),
        // SQLite's own message, without rusqlite's statement and offset.
        rusqlite::Error::SqlInputError { error, msg, .. } => (error.extended_code & 0xff, msg.clone()),
        other => (1, other.to_string()),
    }
}

impl Vm {
    fn db_path(&self, v: &Value) -> std::path::PathBuf {
        std::path::PathBuf::from(self.flat(v).to_string())
    }

    /// Methods of /database and /database/query; None when `name` is not one.
    pub fn database_method(&mut self, id: ObjId, is_query: bool, name: &str, args: &[Value]) -> RtResult<Option<Value>> {
        if self.standby_mode {
            crate::standby::abort_standby(&format!("database:{name}"));
        }
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        if !is_query {
            return Ok(Some(match name {
                "New" | "Open" => {
                    if matches!(arg(0), Value::Null) {
                        return Ok(Some(Value::Null));
                    }
                    match open_database(self.db_path(&arg(0))) {
                        Ok(c) => {
                            self.ext.db.open.insert(id, c);
                            self.ext.db.errors.remove(&id);
                            Value::Num(1.0)
                        }
                        Err(e) => {
                            self.ext.db.errors.insert(id, sql_error(&e));
                            Value::Num(0.0)
                        }
                    }
                }
                "Close" => {
                    self.ext.db.open.remove(&id);
                    Value::Null
                }
                "Error" => Value::Num(self.ext.db.errors.get(&id).map_or(0, |e| e.0) as f32),
                "ErrorMsg" => self.ext.db.errors.get(&id).map(|e| Value::str(&e.1)).unwrap_or(Value::Null),
                _ => return Ok(None),
            }));
        }
        let q = self.ext.db.queries.entry(id).or_default();
        Ok(Some(match name {
            "New" | "Add" => {
                let (text, params) = (self.flat(&arg(0)).to_string(), args.iter().skip(1).map(|v| to_sql(self, v)).collect::<Vec<_>>());
                let q = self.ext.db.queries.entry(id).or_default();
                if q.ran {
                    *q = Query::default();
                }
                q.text.push_str(&text);
                q.params.extend(params);
                Value::Null
            }
            "Clear" => {
                *q = Query::default();
                Value::Null
            }
            "Close" => {
                q.rows.clear();
                q.cursor = None;
                Value::Null
            }
            "Execute" => {
                let target = arg(0);
                let (text, params) = (q.text.clone(), q.params.clone());
                // A /database, or the name of a database file. Never stringify an
                // unopened /database ref into a filename.
                let temp;
                let mut db_ref: Option<ObjId> = None;
                let conn = match &target {
                    Value::Ref(db_id) => {
                        if let Some(c) = self.ext.db.open.get(db_id) {
                            db_ref = Some(*db_id);
                            c
                        } else {
                            return err("Bad database");
                        }
                    }
                    Value::Text(_) | Value::Resource(_) => match open_database(self.db_path(&target)) {
                        Ok(c) => {
                            temp = c;
                            &temp
                        }
                        Err(e) => {
                            let q = self.ext.db.queries.entry(id).or_default();
                            q.error = Some(sql_error(&e));
                            return Ok(Some(Value::Num(0.0)));
                        }
                    },
                    _ => return err("Bad database"),
                };
                let result = run_sql_query(conn, &text, &params);
                let q = self.ext.db.queries.entry(id).or_default();
                q.ran = true;
                q.cursor = None;
                match result {
                    Ok((columns, rows, affected)) => {
                        q.columns = columns;
                        q.rows = rows;
                        q.affected = affected;
                        q.error = None;
                        if let Some(db_id) = db_ref {
                            self.ext.db.errors.remove(&db_id);
                        }
                        Value::Num(1.0)
                    }
                    Err(e) => {
                        q.columns.clear();
                        q.rows.clear();
                        let pair = sql_error(&e);
                        q.error = Some(pair.clone());
                        if let Some(db_id) = db_ref {
                            self.ext.db.errors.insert(db_id, pair);
                        }
                        Value::Num(0.0)
                    }
                }
            }
            "NextRow" => {
                let next = q.cursor.map_or(0, |c| c + 1);
                if next < q.rows.len() {
                    q.cursor = Some(next);
                    Value::Num(1.0)
                } else {
                    q.cursor = Some(q.rows.len());
                    Value::Num(0.0)
                }
            }
            "Reset" => {
                q.cursor = None;
                Value::Null
            }
            "RowsAffected" => Value::Num(q.affected as f32),
            "Columns" => match arg(0) {
                Value::Num(n) => Value::str(q.columns.get((n as usize).wrapping_sub(1)).map(String::as_str).unwrap_or("")),
                _ => Value::list(q.columns.iter().map(|c| Value::str(c)).collect()),
            },
            "GetColumn" => {
                let row = q.cursor.and_then(|c| q.rows.get(c));
                let i = arg(0).as_num().unwrap_or(0.0) as usize;
                row.and_then(|r| r.get(i.wrapping_sub(1))).map(from_sql).unwrap_or(Value::Null)
            }
            "GetRowData" => {
                let Some(row) = q.cursor.and_then(|c| q.rows.get(c)).cloned() else { return Ok(Some(Value::Null)) };
                let columns = q.columns.clone();
                let list = Value::list(Vec::new());
                if let Value::List(l) = &list {
                    let mut l = l.borrow_mut();
                    for (c, v) in columns.iter().zip(&row) {
                        let k = Value::str(c);
                        l.items.push(k.clone());
                        l.assoc.insert(k.key(), from_sql(v));
                    }
                }
                list
            }
            "Error" => Value::Num(q.error.as_ref().map_or(0, |e| e.0) as f32),
            "ErrorMsg" => Value::str(q.error.as_ref().map_or("", |e| e.1.as_str())),
            _ => return Ok(None),
        }))
    }

    /// Legacy `_dm_db_*` database builtins (bridged onto `self.ext.db`).
    pub(crate) fn ext_dm_db(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
        Ok(Some(match name {
            "_dm_db_new_con" => {
                let Some(ty) = self.ty_database.or_else(|| self.find_type("/datum")) else {
                    return err("no builtin type /database");
                };
                let id = self.instantiate(ty)?;
                self.gc_queue_candidate(id);
                Value::Ref(id)
            }
            "_dm_db_new_query" => {
                let Some(ty) = self.find_type("/database/query").or(self.ty_database) else {
                    return err("no builtin type /database/query");
                };
                let id = self.instantiate(ty)?;
                self.ext.db.queries.entry(id).or_default();
                self.gc_queue_candidate(id);
                Value::Ref(id)
            }
            "_dm_db_connect" => {
                if self.standby_mode {
                    crate::standby::abort_standby("database:_dm_db_connect");
                }
                let Some(con_id) = a.first().and_then(Value::as_ref) else {
                    return Ok(Some(Value::Num(0.0)));
                };
                let dbi = self.flat(&arg(1)).to_string();
                let lower = dbi.to_ascii_lowercase();
                let sqlite_path = if let Some(rest) = lower.strip_prefix("dbi:sqlite:") {
                    let offset = dbi.len() - rest.len();
                    Some(dbi[offset..].split(';').next().unwrap_or("").trim().to_string())
                } else if let Some(rest) = lower.strip_prefix("sqlite:") {
                    let offset = dbi.len() - rest.len();
                    Some(dbi[offset..].split(';').next().unwrap_or("").trim().to_string())
                } else if !lower.starts_with("dbi:") && !dbi.is_empty() {
                    Some(dbi.clone())
                } else {
                    None
                };
                match sqlite_path {
                    Some(path) if !path.is_empty() => match open_database(self.db_path(&Value::str(&path))) {
                        Ok(c) => {
                            self.ext.db.open.insert(con_id, c);
                            self.ext.db.errors.remove(&con_id);
                            Value::Num(1.0)
                        }
                        Err(e) => {
                            self.ext.db.errors.insert(con_id, sql_error(&e));
                            Value::Num(0.0)
                        }
                    },
                    _ => {
                        self.ext.db.errors.insert(con_id, (1, format!("unsupported database dbi: {dbi}")));
                        Value::Num(0.0)
                    }
                }
            }
            "_dm_db_is_connected" => {
                let connected = a.first().and_then(Value::as_ref).is_some_and(|id| self.ext.db.open.contains_key(&id));
                Value::bool(connected)
            }
            "_dm_db_quote" => {
                let connected = a.first().and_then(Value::as_ref).is_some_and(|id| self.ext.db.open.contains_key(&id));
                if !connected {
                    Value::str("")
                } else {
                    let s = self.flat(&arg(1));
                    let mut out = String::with_capacity(s.len() + 2);
                    out.push('\'');
                    for ch in s.chars() {
                        if ch == '\'' {
                            out.push_str("''");
                        } else {
                            out.push(ch);
                        }
                    }
                    out.push('\'');
                    Value::str(&out)
                }
            }
            "_dm_db_execute" => {
                if self.standby_mode {
                    crate::standby::abort_standby("database:_dm_db_execute");
                }
                let Some(qid) = a.first().and_then(Value::as_ref) else {
                    return Ok(Some(Value::Num(0.0)));
                };
                let sql_text = self.flat(&arg(1)).to_string();
                let Some(con_id) = a.get(2).and_then(Value::as_ref) else {
                    let q = self.ext.db.queries.entry(qid).or_default();
                    q.error = Some((1, "Bad database".to_string()));
                    return Ok(Some(Value::Num(0.0)));
                };
                let params: Vec<Sql> = match a.get(4) {
                    Some(Value::List(l)) => l.borrow().items.iter().map(|v| to_sql(self, v)).collect(),
                    _ => Vec::new(),
                };
                let Some(conn) = self.ext.db.open.get(&con_id) else {
                    let pair = (1, "Not connected".to_string());
                    self.ext.db.queries.entry(qid).or_default().error = Some(pair.clone());
                    self.ext.db.errors.insert(con_id, pair);
                    return Ok(Some(Value::Num(0.0)));
                };
                let result = run_sql_query(conn, &sql_text, &params);
                let q = self.ext.db.queries.entry(qid).or_default();
                q.text = sql_text;
                q.params = params;
                q.ran = true;
                q.cursor = None;
                match result {
                    Ok((columns, rows, affected)) => {
                        q.columns = columns;
                        q.rows = rows;
                        q.affected = affected;
                        q.error = None;
                        self.ext.db.errors.remove(&con_id);
                        Value::Num(1.0)
                    }
                    Err(e) => {
                        q.columns.clear();
                        q.rows.clear();
                        let pair = sql_error(&e);
                        q.error = Some(pair.clone());
                        self.ext.db.errors.insert(con_id, pair);
                        Value::Num(0.0)
                    }
                }
            }
            "_dm_db_next_row" => {
                let Some(qid) = a.first().and_then(Value::as_ref) else {
                    return Ok(Some(Value::Num(0.0)));
                };
                let row = {
                    let Some(q) = self.ext.db.queries.get_mut(&qid) else {
                        return Ok(Some(Value::Num(0.0)));
                    };
                    let next = q.cursor.map_or(0, |c| c + 1);
                    if next < q.rows.len() {
                        q.cursor = Some(next);
                        Some(q.rows[next].clone())
                    } else {
                        q.cursor = Some(q.rows.len());
                        None
                    }
                };
                match row {
                    Some(row) => {
                        if let Some(Value::List(l)) = a.get(1) {
                            let new_items: Vec<Value> = row.iter().map(from_sql).collect();
                            let old_items: Vec<Value> = l.borrow().items.to_vec();
                            for v in &new_items {
                                self.gc_list_retain_item(l, v);
                            }
                            l.borrow_mut().items = new_items.into();
                            for v in &old_items {
                                self.gc_list_release_item(l, v);
                            }
                        }
                        Value::Num(1.0)
                    }
                    None => Value::Num(0.0),
                }
            }
            "_dm_db_rows_affected" => {
                let n = a.first().and_then(Value::as_ref)
                    .and_then(|id| self.ext.db.queries.get(&id))
                    .map_or(0, |q| q.affected);
                Value::Num(n as f32)
            }
            "_dm_db_row_count" => {
                let n = a.first().and_then(Value::as_ref)
                    .and_then(|id| self.ext.db.queries.get(&id))
                    .map_or(0, |q| q.rows.len());
                Value::Num(n as f32)
            }
            "_dm_db_error_msg" => {
                let msg = a.first().and_then(Value::as_ref).and_then(|id| {
                    self.ext.db.queries.get(&id)
                        .and_then(|q| q.error.as_ref().map(|e| e.1.as_str()))
                        .or_else(|| self.ext.db.errors.get(&id).map(|e| e.1.as_str()))
                });
                Value::str(msg.unwrap_or(""))
            }
            "_dm_db_columns" => {
                let cols = a.first().and_then(Value::as_ref)
                    .and_then(|id| self.ext.db.queries.get(&id))
                    .map(|q| q.columns.clone())
                    .unwrap_or_default();
                if let Some(Value::Path(ty)) = a.get(1) {
                    let ty = *ty;
                    if self.ty(ty).path != "/list" {
                        let mut out = Vec::with_capacity(cols.len());
                        for col in cols {
                            let id = self.instantiate(ty)?;
                            self.gc_assign_own_sym(id, sym::NAME, Value::str(&col));
                            self.gc_queue_candidate(id);
                            out.push(Value::Ref(id));
                        }
                        return Ok(Some(Value::list(out)));
                    }
                }
                Value::list(cols.iter().map(|c| Value::str(c)).collect())
            }
            "_dm_db_close" => {
                if let Some(id) = a.first().and_then(Value::as_ref) {
                    self.ext.db.open.remove(&id);
                    if let Some(q) = self.ext.db.queries.get_mut(&id) {
                        q.rows.clear();
                        q.cursor = None;
                    }
                }
                Value::Num(1.0)
            }
            _ => return Ok(None),
        }))
    }
}

fn run_sql_query(
    conn: &rusqlite::Connection,
    text: &str,
    params: &[Sql],
) -> rusqlite::Result<(Vec<String>, Vec<Vec<Sql>>, i64)> {
    let mut stmt = conn.prepare_cached(text)?;
    let columns: Vec<String> = stmt.column_names().iter().map(|c| c.to_string()).collect();
    let n = columns.len();
    let nparams = stmt.parameter_count();
    let mut rows = Vec::new();
    let mut cursor = if params.len() >= nparams {
        stmt.query(rusqlite::params_from_iter(params[..nparams].iter()))?
    } else {
        let mut padded = Vec::with_capacity(nparams);
        padded.extend_from_slice(params);
        padded.resize(nparams, Sql::Null);
        stmt.query(rusqlite::params_from_iter(padded.iter()))?
    };
    while let Some(row) = cursor.next()? {
        rows.push((0..n).map(|i| row.get::<_, Sql>(i)).collect::<rusqlite::Result<Vec<_>>>()?);
    }
    drop(cursor);
    Ok((columns, rows, conn.changes() as i64))
}

fn open_database(path: std::path::PathBuf) -> rusqlite::Result<rusqlite::Connection> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let conn = rusqlite::Connection::open(path)?;
    conn.execute_batch("PRAGMA busy_timeout=5000; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
    Ok(conn)
}

#[test]
fn file_database_uses_wal_normal_sync_and_busy_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let conn = open_database(dir.path().join("world.db")).unwrap();
    let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(mode, "wal");
    for (query, expected) in [("PRAGMA synchronous", 1), ("PRAGMA busy_timeout", 5000)] {
        let value: i32 = conn.query_row(query, [], |r| r.get(0)).unwrap();
        assert_eq!(value, expected);
    }
}

#[cfg(test)]
mod tests {
    use crate::{run_headless_case, HeadlessConfig};

    #[test]
    fn database_error_sync_unopened_excess_params_and_legacy_dm_db() {
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("db_parity.dme");
            let test_db = dir.path().join("sub/nested/test.sqlite").display().to_string().replace('\\', "/");
            let legacy_db = dir.path().join("sub/nested/legacy.sqlite").display().to_string().replace('\\', "/");
            let src = format!(
                r#"
/world/New()
	var/database/unopen = new()
	var/database/query/q0 = new("SELECT 1")
	world.log << "INIT:[isnull(unopen.ErrorMsg())]|[q0.ErrorMsg() == ""]"
	try
		q0.Execute(unopen)
		world.log << "UNOPEN:OK"
	catch(var/exception/e)
		world.log << "UNOPEN:ERR:[e.name]"
	var/database/db = new("{test_db}")
	var/database/query/q1 = new("SELECT ?", 42, "ignored_extra")
	var/ok = q1.Execute(db)
	world.log << "EXTRA:[ok]|[q1.Error()]|[fexists("{test_db}")]"
	var/database/query/q2 = new("SELECT * FROM missing_tbl")
	var/r2 = q2.Execute(db)
	world.log << "SYNC:[r2]|[q2.Error() == db.Error()]|[q2.ErrorMsg() == db.ErrorMsg()]|[q2.ErrorMsg() != ""]"
	var/con = _dm_db_new_con()
	var/cok = _dm_db_connect(con, "dbi:sqlite:{legacy_db}", "", "", "", null)
	var/lq = _dm_db_new_query()
	_dm_db_execute(lq, "CREATE TABLE t(a INT, b TEXT)", con, null, null)
	_dm_db_execute(lq, "INSERT INTO t VALUES (7, 'ok')", con, null, null)
	var/ra = _dm_db_rows_affected(lq)
	_dm_db_execute(lq, "SELECT a, b FROM t", con, null, null)
	var/rc = _dm_db_row_count(lq)
	var/list/row = list()
	var/nr = _dm_db_next_row(lq, row, null)
	world.log << "LEGACY:[cok]|[_dm_db_is_connected(con)]|[ra]|[rc]|[nr]|[row[1]]|[row[2]]"
	_dm_db_close(con)
	world.log << "CLOSED:[_dm_db_is_connected(con)]"
	del(world)
"#
            );
            std::fs::write(&dme, src).unwrap();
            let res = run_headless_case(
                &dme,
                &HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                    ..HeadlessConfig::default()
                },
            )
            .unwrap();
            assert_eq!(
                res.world_log,
                vec![
                    "INIT:1|1",
                    "UNOPEN:ERR:Bad database",
                    "EXTRA:1|0|1",
                    "SYNC:0|1|1|1",
                    "LEGACY:1|1|1|1|1|7|ok",
                    "CLOSED:0",
                ],
                "vm_enabled={vm_enabled}"
            );
        }
    }
}
