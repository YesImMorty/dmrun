//! BYOND's /database (SQLite) and /database/query.
//!
//! A query collects SQL text and `?` parameters with Add() (or New()), runs
//! with Execute(db), and keeps all result rows; NextRow() steps through them.
//! Columns are numbered from 1, as in BYOND (tests/diff/database.dme).

use rusqlite::types::Value as Sql;

use crate::interp::{RtResult, Vm};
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
                // A /database, or the name of a database file.
                let temp;
                let conn = match target.as_ref().and_then(|db| self.ext.db.open.get(&db)) {
                    Some(c) => c,
                    None => match open_database(self.db_path(&target)) {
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
                };
                let result = (|| -> rusqlite::Result<(Vec<String>, Vec<Vec<Sql>>, i64)> {
                    let mut stmt = conn.prepare_cached(&text)?;
                    let columns: Vec<String> = stmt.column_names().iter().map(|c| c.to_string()).collect();
                    let n = columns.len();
                    let mut rows = Vec::new();
                    let mut cursor = stmt.query(rusqlite::params_from_iter(params.iter()))?;
                    while let Some(row) = cursor.next()? {
                        rows.push((0..n).map(|i| row.get::<_, Sql>(i)).collect::<rusqlite::Result<Vec<_>>>()?);
                    }
                    drop(cursor);
                    Ok((columns, rows, conn.changes() as i64))
                })();
                let q = self.ext.db.queries.entry(id).or_default();
                q.ran = true;
                q.cursor = None;
                match result {
                    Ok((columns, rows, affected)) => {
                        q.columns = columns;
                        q.rows = rows;
                        q.affected = affected;
                        q.error = None;
                        Value::Num(1.0)
                    }
                    Err(e) => {
                        q.columns.clear();
                        q.rows.clear();
                        q.error = Some(sql_error(&e));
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
            "ErrorMsg" => q.error.as_ref().map(|e| Value::str(&e.1)).unwrap_or(Value::Null),
            _ => return Ok(None),
        }))
    }
}

fn open_database(path: std::path::PathBuf) -> rusqlite::Result<rusqlite::Connection> {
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
