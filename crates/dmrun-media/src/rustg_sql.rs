//! MariaDB pool and query wire format adapted from tgstation/rust-g 7.0.0.
//! See vendor/RUST-G-LICENSE. Pool handles are scoped to the world.
use mysql::{
    consts::{ColumnFlags, ColumnType::*},
    prelude::Queryable,
    OptsBuilder, Params, Pool, PoolConstraints, PoolOpts,
};
use serde::Deserialize;
use serde_json::{json, map::Map, Number};
use std::collections::HashMap;
use std::{error::Error, time::Duration};

const DEFAULT_PORT: u16 = 3306;
// The `mysql` crate defaults to 10 and 100 for these, but that is too large.
const DEFAULT_MIN_THREADS: usize = 1;
const DEFAULT_MAX_THREADS: usize = 10;

#[derive(Deserialize)]
struct ConnectOptions {
    host: Option<String>,
    port: Option<u16>,
    user: Option<String>,
    pass: Option<String>,
    db_name: Option<String>,
    read_timeout: Option<f32>,
    write_timeout: Option<f32>,
    min_threads: Option<usize>,
    max_threads: Option<usize>,
}

#[derive(Default)]
pub struct Pools {
    // rust_g's usize handles are 32-bit in the stock DreamDaemon.
    next: u32,
    pools: HashMap<u32, Pool>,
}

impl Pools {
    pub fn connect(&mut self, options: &str) -> String {
        let result = serde_json::from_str::<ConnectOptions>(options)
            .map_err(|e| e.to_string())
            .and_then(|opts| create_pool(opts).map_err(|e| e.to_string()));
        match result {
            Ok(pool) => {
                let handle = self.next;
                self.next = self.next.wrapping_add(1);
                self.pools.insert(handle, pool);
                json!({"status":"ok", "handle":handle.to_string()}).to_string()
            }
            Err(e) => err_to_json(e),
        }
    }

    pub fn status(&mut self, handle: &str, disconnect: bool) -> String {
        let id = match handle.parse::<u32>() {
            Ok(n) => n,
            Err(e) => return err_to_json(e),
        };
        let status = if disconnect {
            if self.pools.remove(&id).is_some() {
                "success"
            } else {
                "offline"
            }
        } else if self.pools.contains_key(&id) {
            "online"
        } else {
            "offline"
        };
        json!({"status":status}).to_string()
    }

    pub fn query(
        &self,
        handle: &str,
        statement: String,
        params: String,
    ) -> impl FnOnce() -> String + Send + 'static {
        let pool = handle.parse::<u32>().map(|id| self.pools.get(&id).cloned());
        move || match pool {
            Err(e) => err_to_json(e),
            Ok(None) => json!({"status":"offline"}).to_string(),
            Ok(Some(pool)) => run_query(pool, &statement, &params)
                .map(|v| v.to_string())
                .unwrap_or_else(err_to_json),
        }
    }
}
fn create_pool(options: ConnectOptions) -> Result<Pool, Box<dyn Error>> {
    let pool_constraints = PoolConstraints::new(
        options.min_threads.unwrap_or(DEFAULT_MIN_THREADS),
        options.max_threads.unwrap_or(DEFAULT_MAX_THREADS),
    )
    .unwrap_or(PoolConstraints::new_const::<
        DEFAULT_MIN_THREADS,
        DEFAULT_MAX_THREADS,
    >());

    let pool_opts = PoolOpts::with_constraints(PoolOpts::new(), pool_constraints);

    let builder = OptsBuilder::new()
        .ip_or_hostname(options.host)
        .tcp_port(options.port.unwrap_or(DEFAULT_PORT))
        // Work around addresses like `localhost:3307` defaulting to socket as
        // if the port were the default too.
        .prefer_socket(options.port.is_none_or(|p| p == DEFAULT_PORT))
        .user(options.user)
        .pass(options.pass)
        .db_name(options.db_name)
        .read_timeout(
            options
                .read_timeout
                .map(Duration::try_from_secs_f32)
                .transpose()?,
        )
        .write_timeout(
            options
                .write_timeout
                .map(Duration::try_from_secs_f32)
                .transpose()?,
        )
        .pool_opts(pool_opts);

    let pool = Pool::new(builder)?;

    Ok(pool)
}

fn run_query(pool: Pool, query: &str, params: &str) -> Result<serde_json::Value, Box<dyn Error>> {
    let mut conn = pool.get_conn()?;
    let query_result = conn.exec_iter(query, params_from_json(params))?;
    let affected = query_result.affected_rows();
    let last_insert_id = query_result.last_insert_id();
    let mut columns = Vec::new();
    for col in query_result.columns().as_ref().iter() {
        columns.push(json! {{
            "name": col.name_str(),
            // Expansion room left for other column metadata.
        }});
    }

    let mut rows: Vec<serde_json::Value> = Vec::new();
    for row in query_result {
        let row = row?;
        let mut json_row: Vec<serde_json::Value> = Vec::new();
        for (i, col) in row.columns_ref().iter().enumerate() {
            let ctype = col.column_type();
            let value = row
                .as_ref(i)
                .ok_or("length of row was smaller than column count")?;
            let converted = match value {
                mysql::Value::Bytes(b) => match ctype {
                    MYSQL_TYPE_VARCHAR | MYSQL_TYPE_STRING | MYSQL_TYPE_VAR_STRING => {
                        serde_json::Value::String(String::from_utf8_lossy(b).into_owned())
                    }
                    MYSQL_TYPE_BLOB
                    | MYSQL_TYPE_LONG_BLOB
                    | MYSQL_TYPE_MEDIUM_BLOB
                    | MYSQL_TYPE_TINY_BLOB => {
                        if col.flags().contains(ColumnFlags::BINARY_FLAG) {
                            serde_json::Value::Array(
                                b.iter()
                                    .map(|x| serde_json::Value::Number(Number::from(*x)))
                                    .collect(),
                            )
                        } else {
                            serde_json::Value::String(String::from_utf8_lossy(b).into_owned())
                        }
                    }
                    _ => serde_json::Value::Null,
                },
                mysql::Value::Float(f) => serde_json::Value::Number(
                    Number::from_f64(f64::from(*f)).unwrap_or_else(|| Number::from(0)),
                ),
                mysql::Value::Double(f) => serde_json::Value::Number(
                    Number::from_f64(*f).unwrap_or_else(|| Number::from(0)),
                ),
                mysql::Value::Int(i) => serde_json::Value::Number(Number::from(*i)),
                mysql::Value::UInt(u) => serde_json::Value::Number(Number::from(*u)),
                mysql::Value::Date(year, month, day, hour, minute, second, _ms) => {
                    serde_json::Value::String(format!(
                        "{year}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
                    ))
                }
                _ => serde_json::Value::Null,
            };
            json_row.push(converted);
        }
        rows.push(serde_json::Value::Array(json_row));
    }

    Ok(json! {{
        "status": "ok",
        "affected": affected,
        "last_insert_id": last_insert_id,
        "columns": columns,
        "rows": rows,
    }})
}

// ----------------------------------------------------------------------------
// Helpers

fn err_to_json<E: std::fmt::Display>(e: E) -> String {
    json!({
        "status": "err",
        "data": &e.to_string()
    })
    .to_string()
}

fn json_to_mysql(val: serde_json::Value) -> mysql::Value {
    match val {
        serde_json::Value::Bool(b) => mysql::Value::UInt(b as u64),
        serde_json::Value::Number(i) => {
            if let Some(v) = i.as_u64() {
                mysql::Value::UInt(v)
            } else if let Some(v) = i.as_i64() {
                mysql::Value::Int(v)
            } else if let Some(v) = i.as_f64() {
                mysql::Value::Float(v as f32) // Loses precision.
            } else {
                mysql::Value::NULL
            }
        }
        serde_json::Value::String(s) => mysql::Value::Bytes(s.into()),
        serde_json::Value::Array(a) => mysql::Value::Bytes(
            a.into_iter()
                .map(|x| {
                    if let serde_json::Value::Number(n) = x {
                        n.as_u64().unwrap_or(0) as u8
                    } else {
                        0
                    }
                })
                .collect(),
        ),
        _ => mysql::Value::NULL,
    }
}

fn array_to_params(params: Vec<serde_json::Value>) -> Params {
    if params.is_empty() {
        Params::Empty
    } else {
        Params::Positional(params.into_iter().map(json_to_mysql).collect())
    }
}

fn object_to_params(params: Map<std::string::String, serde_json::Value>) -> Params {
    if params.is_empty() {
        Params::Empty
    } else {
        Params::Named(
            params
                .into_iter()
                .map(|(key, val)| {
                    let key_bytes: Vec<u8> = key.into_bytes();
                    (key_bytes, json_to_mysql(val))
                })
                .collect::<HashMap<_, _>>(),
        )
    }
}

fn params_from_json(params: &str) -> Params {
    match serde_json::from_str(params) {
        Ok(serde_json::Value::Object(o)) => object_to_params(o),
        Ok(serde_json::Value::Array(a)) => array_to_params(a),
        _ => Params::Empty,
    }
}
