use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::mpsc::{self, TryRecvError, TrySendError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aho_corasick::{AhoCorasick, Input, MatchKind};
use chrono::{DateTime, FixedOffset, Utc};
use rand::Rng;
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value as Json};
use sha2::{Digest, Sha256, Sha512};

use crate::fast::{HashMap, HashSet};
use crate::gags;
use crate::interp::*;
use crate::value::*;
use super::encoding::{base64, decode_base32, decode_base64, hash, url_decode, url_encode};
use super::rustg_ext;
use super::state::RustgJob;
use super::util::arg;

// Keep load-time symbol lookup and call-time dispatch in the same table.
macro_rules! exports {
    ($name:expr, $execute:expr; $($pattern:pat => $body:expr),+ $(,)?) => {
        match $name {
            $($pattern => if $execute { $body } else { Value::Null },)+
            _ => return Ok(None),
        }
    }
}

impl Vm {
    fn start_rustg_job(&mut self, run: impl FnOnce() -> String + Send + 'static) -> Value {
        self.start_rustg_job_with_output(None, run)
    }

    fn start_rustg_job_with_output(
        &mut self,
        iconforge_output: Option<String>,
        run: impl FnOnce() -> String + Send + 'static,
    ) -> Value {
        static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(0);
        let mut sequence = NEXT_JOB_ID.load(AtomicOrdering::Relaxed);
        loop {
            let Some(next) = sequence.checked_add(1) else {
                return Value::str("Job identifiers exhausted");
            };
            match NEXT_JOB_ID.compare_exchange_weak(
                sequence, next, AtomicOrdering::Relaxed, AtomicOrdering::Relaxed,
            ) {
                Ok(_) => break,
                Err(current) => sequence = current,
            }
        }
        let (sender, receiver) = mpsc::channel();
        if let Err(error) = std::thread::Builder::new().spawn(move || {
            let _ = sender.send(run());
        }) {
            return Value::str(&error.to_string());
        }
        let id = sequence.to_string();
        self.ext.jobs.insert(id.clone(), RustgJob { receiver, iconforge_output });
        Value::str(&id)
    }

    fn check_rustg_job(&mut self, id: &str) -> Value {
        let Some(job) = self.ext.jobs.get(id) else { return Value::str("NO SUCH JOB") };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return Value::str("NO RESULTS YET"),
            Err(TryRecvError::Disconnected) => "JOB PANICKED".into(),
        };
        if let Some(path) = self.ext.jobs.remove(id).and_then(|job| job.iconforge_output) {
            crate::icons::invalidate(&path);
        }
        Value::str(&result)
    }

    fn extension(&mut self, library: &str, func: &str, args: &[Value], execute: bool, usr: Value) -> RtResult<Value> {
        let rustg = matches!(library.rsplit('/').next(), Some("rust_g" | "rust_g.dll" | "librust_g.so"))
            && crate::byond_api::relative_library_path(library).is_some();
        if self.standby_mode {
            // Only the built-in implementation is isolated. Never enter an
            // external library or run an export that writes shared state.
            let external = crate::settings::env_var_os("DMRUN_RUSTG_EXTERNAL").as_deref() == Some("1".as_ref());
            if !rustg || external {
                crate::standby::abort_standby(&format!("rust_g:external:{library}:{func}"));
            }
            if execute {
                if crate::standby::overlay_active() {
                    if func.starts_with("redis_") {
                        crate::standby::abort_standby(&format!("rust_g:{func}"));
                    }
                    if matches!(func, "sql_query_blocking" | "sql_query_async") {
                        let sql_text = self.flat(&arg(args, 1));
                        if !crate::standby::sql_allowed_in_round_end(&sql_text) {
                            let preview: String = sql_text.chars().take(80).collect();
                            crate::standby::abort_standby(&format!("rust_g:sql_write:{preview}"));
                        }
                    }
                } else {
                    let writes = ["http_", "sql_", "redis_", "log_", "iconforge_"].iter().any(|p| func.starts_with(p))
                        || matches!(
                            func,
                            "file_write"
                                | "file_append"
                                | "create_qr_code_png"
                                | "dmi_create_png"
                                | "dmi_resize_png"
                                | "dmi_inject_metadata"
                                | "dmi_strip_metadata"
                        );
                    if writes {
                        crate::standby::abort_standby(&format!("rust_g:{func}"));
                    }
                }
            }
        }
        if execute && matches!(func, "file_read" | "file_exists" | "file_get_line_count" | "file_seek_line"
                | "hash_file" | "toml_file_to_json" | "dmi_icon_states" | "dmi_read_metadata") {
            let pos = usize::from(func == "hash_file");
            crate::standby::opened(Path::new(self.flat(&arg(args, pos)).as_ref()));
        }
        let response = (|| {
            if !rustg {
                return self.byond_api_call(library, func, args, usr, execute);
            }
            if crate::settings::env_var_os("DMRUN_RUSTG_EXTERNAL").as_deref() == Some("1".as_ref()) {
                if let Some(value) = self.byond_api_call(library, func, args, usr, execute)? {
                    return Ok(Some(value));
                }
                return self.rustg_export(func, args, execute);
            }
            if let Some(value) = self.rustg_export(func, args, execute)? {
                return Ok(Some(value));
            }
            if self.standby_mode {
                crate::standby::abort_standby(&format!("rust_g:unimplemented:{library}:{func}"));
            }
            self.byond_api_call(library, func, args, usr, execute)
        })();
        match response {
            Ok(Some(value)) => {
                self.audit_extension(library, func, if execute { "success" } else { "loaded" });
                Ok(value)
            }
            Ok(None) => {
                self.audit_extension(library, func, if execute { "unimplemented" } else { "load_failed" });
                err(format!("{library}: undefined symbol: {func}"))
            }
            Err(error) => {
                self.audit_extension(library, func, if execute { "call_failed" } else { "load_failed" });
                Err(error)
            }
        }
    }

    pub fn load_ext(&mut self, library: &str, func: &str) -> RtResult<Value> {
        if crate::ops_guards::security_mode() == crate::ops_guards::SecurityMode::Ultrasafe {
            self.warn_once("load_ext-ultrasafe", "load_ext() is blocked in --ultrasafe mode");
            return Ok(Value::Null);
        }
        self.extension(library, func, &[], false, Value::Null)?;
        Ok(Value::External(std::rc::Rc::new((library.to_owned(), func.to_owned()))))
    }

    pub fn call_ext(&mut self, library: &str, func: &str, a: &[Value], usr: Value) -> RtResult<Value> {
        if crate::ops_guards::security_mode() == crate::ops_guards::SecurityMode::Ultrasafe {
            self.warn_once("call_ext-ultrasafe", "call_ext() is blocked in --ultrasafe mode");
            return Ok(Value::Null);
        }
        self.extension(library, func, a, true, usr)
    }

    fn resolve_standby_read(&self, raw: &str) -> Option<std::path::PathBuf> {
        let path = Path::new(raw);
        if self.standby_mode && crate::standby::overlay_active() {
            return match crate::standby::overlay_read_path(path) {
                crate::standby::OverlayRead::Deleted => None,
                crate::standby::OverlayRead::Overlay(staged) => Some(staged),
                crate::standby::OverlayRead::Real => Some(path.to_path_buf()),
            };
        }
        Some(path.to_path_buf())
    }

    fn resolve_standby_write(&self, func: &str, raw: &str, copy_existing: bool) -> String {
        if !(self.standby_mode && crate::standby::overlay_active()) {
            return raw.to_string();
        }
        let path = Path::new(raw);
        let existing_real = if copy_existing {
            match crate::standby::overlay_read_path(path) {
                crate::standby::OverlayRead::Overlay(staged) => {
                    return staged.to_string_lossy().into_owned();
                }
                crate::standby::OverlayRead::Real if path.is_file() => Some(path.to_path_buf()),
                _ => None,
            }
        } else {
            None
        };
        let staged = crate::standby::overlay_write_path(path)
            .unwrap_or_else(|| crate::standby::abort_standby(&format!("rust_g:{func}:outside:{raw}")));
        if let Some(src) = existing_real {
            let _ = std::fs::copy(src, &staged);
        }
        staged.to_string_lossy().into_owned()
    }

    fn rustg_export(&mut self, func: &str, a: &[Value], execute: bool) -> RtResult<Option<Value>> {
        let s = |vm: &Vm, i: usize| -> String { vm.flat(&arg(a, i)).to_string() };
        let truthy = |b: bool| Value::str(if b { "true" } else { "false" });
        Ok(Some(exports!(func, execute;
            "uuid_v4" => Value::str(&uuid::Uuid::new_v4().to_string()),
            "uuid_v7" => Value::str(&uuid::Uuid::now_v7().to_string()),
            "get_version" => Value::str("dmrun-rustg-subset"),
            "http_request_async" | "http_request_blocking" | "http_request_fire_and_forget" => {
                let method = s(self, 0);
                let url = s(self, 1);
                let standby_active = self.standby_mode && crate::standby::overlay_active();
                if standby_active {
                    if func == "http_request_fire_and_forget" {
                        return Ok(Some(Value::str("ok")));
                    }
                    if !crate::standby::http_get_allowed_in_standby(&method, &url) {
                        let msg = "standby: outbound http deferred".to_string();
                        return Ok(Some(if func == "http_request_async" {
                            self.start_rustg_job(move || msg)
                        } else {
                            Value::str(&msg)
                        }));
                    }
                }
                let mut options = s(self, 4);
                if standby_active && !options.is_empty() {
                    if let Ok(mut parsed) = serde_json::from_str::<serde_json::Value>(&options) {
                        if let Some(obj) = parsed.as_object_mut() {
                            if let Some(out) = obj
                                .get("output_filename")
                                .and_then(|v| v.as_str())
                                .filter(|p| !p.is_empty())
                                .map(str::to_owned)
                            {
                                let staged = self.resolve_standby_write(func, &out, false);
                                obj.insert("output_filename".to_owned(), serde_json::Value::String(staged));
                            }
                            if let Some(body_file) = obj
                                .get("body_filename")
                                .and_then(|v| v.as_str())
                                .filter(|p| !p.is_empty())
                                .map(str::to_owned)
                            {
                                if let Some(resolved) = self.resolve_standby_read(&body_file) {
                                    obj.insert(
                                        "body_filename".to_owned(),
                                        serde_json::Value::String(resolved.to_string_lossy().into_owned()),
                                    );
                                }
                            }
                            if let Ok(rewritten) = serde_json::to_string(&parsed) {
                                options = rewritten;
                            }
                        }
                    }
                }
                let req = match super::http::RustgRequest::prepare(&method, &url, s(self, 2), &s(self, 3), &options) {
                    Ok(req) => req,
                    Err(e) => return Ok(Some(Value::str(&e.to_string()))),
                };
                if func == "http_request_fire_and_forget" {
                    match std::thread::Builder::new().spawn(move || { let _ = req.send(true); }) {
                        Ok(_) => Value::str("ok"),
                        Err(e) => Value::str(&e.to_string()),
                    }
                } else {
                    let run = move || req.send(false).unwrap_or_else(|e| e.to_string());
                    if func == "http_request_async" { self.start_rustg_job(run) } else { Value::str(&run()) }
                }
            },
            "sound_len" => Value::str(&crate::rustg_sound::sound_len(&s(self, 0))),
            "sound_len_list" => Value::str(&crate::rustg_sound::sound_len_list(&s(self, 0))),
            "cave_system_generator_generate" => {
                let args: Vec<_> = (0..14).map(|i| s(self, i)).collect();
                Value::str(&crate::rustg_cave::generate(&args))
            },
            "worley_generate" => {
                let args = std::array::from_fn(|i| s(self, i));
                Value::str(&worley_generate(&args).unwrap_or_default())
            },
            "roll_dice" => Value::str(&roll_dice(&s(self, 0)).map_or_else(str::to_owned, |n| n.to_string())),
            "redis_connect" => Value::str(&self.ext.redis_rq.pubsub.connect(&s(self, 0))),
            "redis_disconnect" => {
                self.ext.redis_rq.pubsub = RedisPubSub::default();
                Value::str("")
            },
            "redis_subscribe" => Value::str(&self.ext.redis_rq.pubsub.send(RedisAction::Subscribe(s(self, 0)))),
            "redis_publish" => Value::str(&self.ext.redis_rq.pubsub.send(RedisAction::Publish(s(self, 0), s(self, 1)))),
            "redis_get_messages" => Value::str(&self.ext.redis_rq.pubsub.messages()),
            "redis_connect_rq" => Value::str(&self.ext.redis_rq.connect(&s(self, 0))),
            "redis_disconnect_rq" => Value::str(&self.ext.redis_rq.disconnect()),
            "redis_lpush" => Value::str(&self.ext.redis_rq.lpush(&s(self, 0), &s(self, 1))),
            "redis_lrange" => Value::str(&self.ext.redis_rq.lrange(&s(self, 0), &s(self, 1), &s(self, 2))),
            "redis_lpop" => Value::str(&self.ext.redis_rq.lpop(&s(self, 0), &s(self, 1))),
            "dbp_generate" => {
                let parsed = (s(self, 1).parse::<usize>(), s(self, 2).parse::<usize>(),
                    s(self, 3).parse::<usize>(), s(self, 4).parse::<f32>(), s(self, 5).parse::<f32>());
                if let (Ok(accuracy), Ok(stamp_size), Ok(world_size), Ok(lower), Ok(upper)) = parsed {
                    let map = dmrun_media::dbpnoise::gen_noise(&s(self, 0), accuracy, stamp_size, world_size, lower, upper);
                    let result: String = map.into_iter().flatten().map(|cell| if cell { '1' } else { '0' }).collect();
                    Value::str(&result)
                } else {
                    Value::str("")
                }
            },
            "file_read" => {
                let p = s(self, 0);
                if self.standby_mode && crate::standby::overlay_active() {
                    let text = match crate::standby::overlay_read_path(Path::new(&p)) {
                        crate::standby::OverlayRead::Deleted => String::new(),
                        crate::standby::OverlayRead::Overlay(staged) => {
                            std::fs::read_to_string(&staged).map(|t| t.replace('\r', "")).unwrap_or_default()
                        }
                        crate::standby::OverlayRead::Real => {
                            std::fs::read_to_string(&p).map(|t| t.replace('\r', "")).unwrap_or_default()
                        }
                    };
                    return Ok(Some(Value::str(&text)));
                }
                self.ext.sf.io_flush_path(Path::new(&p));
                Value::str(&std::fs::read_to_string(&p)
                    .map(|text| text.replace('\r', "")).unwrap_or_default())
            },
            "file_exists" => {
                let p = s(self, 0);
                let path = Path::new(&p);
                if self.standby_mode && crate::standby::overlay_active() {
                    let exists = match crate::standby::overlay_read_path(path) {
                        crate::standby::OverlayRead::Deleted => false,
                        crate::standby::OverlayRead::Overlay(staged) => staged.exists(),
                        crate::standby::OverlayRead::Real => path.exists(),
                    };
                    return Ok(Some(truthy(exists)));
                }
                truthy(self.ext.sf.io_path_pending_exists(path) || path.exists())
            },
            "file_write" | "file_append" | "log_write" => {
                let (data, path) = if func == "log_write" { (s(self, 1), s(self, 0)) } else { (s(self, 0), s(self, 1)) };
                let icon_key = icon_cache_key(&path);
                if self.standby_mode && crate::standby::overlay_active() {
                    self.snapshot_file_icons(&icon_key);
                    let Some(staged) = crate::standby::overlay_write_path(Path::new(&path)) else {
                        // Early boot logging before `GLOB.log_directory` is initialized can pass
                        // paths like `"/i18n_misses.log"`. Match live read-only/unprivileged behavior
                        // (return an error string without writing to disk) instead of aborting standby.
                        if func == "log_write" {
                            return Ok(Some(Value::str("permission denied (standby sandbox)")));
                        }
                        crate::standby::abort_standby(&format!("rust_g:{func}:outside:{path}"));
                    };
                    let result = match func {
                        "file_write" => write_rustg_file(&staged, &data),
                        "file_append" => std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&staged)
                            .and_then(|mut f| std::io::Write::write_all(&mut f, data.as_bytes())),
                        _ => write_rustg_log(&staged, &data, s(self, 2) != "false"),
                    };
                    return Ok(Some(match result {
                        Ok(()) => {
                            crate::icons::invalidate(&icon_key);
                            Value::str("")
                        }
                        Err(error) => Value::str(&error.to_string()),
                    }));
                }
                self.snapshot_file_icons(&icon_key);
                let target = Path::new(&path);
                let result = match func {
                    "file_write" => {
                        self.ext.sf.io_before_overwrite(target);
                        RUSTG_LOGS.with(|logs| { logs.borrow_mut().remove(target); });
                        let res = write_rustg_file(target, &data);
                        if res.is_ok() {
                            self.ext.sf.io_overwrite_completed(target, true);
                        }
                        res
                    }
                    "file_append" => {
                        RUSTG_LOGS.with(|logs| { logs.borrow_mut().remove(target); });
                        self.ext.sf.io_append_text_result(target, data.into_bytes())
                    }
                    _ => {
                        self.ext.sf.io_flush_path(target);
                        write_rustg_log(target, &data, s(self, 2) != "false")
                    }
                };
                match result {
                    Ok(()) => {
                        crate::icons::invalidate(&icon_key);
                        Value::str("")
                    }
                    Err(error) => Value::str(&error.to_string()),
                }
            },
            "log_close_all" => {
                RUSTG_LOGS.with(|logs| logs.borrow_mut().clear());
                Value::str("")
            },
            "file_get_line_count" => {
                let p = s(self, 0);
                let Some(resolved) = self.resolve_standby_read(&p) else {
                    return Ok(Some(Value::str("")));
                };
                if !self.standby_mode {
                    self.ext.sf.io_flush_path(&resolved);
                }
                Value::str(&std::fs::File::open(&resolved)
                    .map(|file| BufReader::new(file).lines().count().to_string()).unwrap_or_default())
            },
            "file_seek_line" => {
                let p = s(self, 0);
                let Some(resolved) = self.resolve_standby_read(&p) else {
                    return Ok(Some(Value::str("")));
                };
                if !self.standby_mode {
                    self.ext.sf.io_flush_path(&resolved);
                }
                Value::str(&rustg_ext::file_seek_line(&resolved.to_string_lossy(), &s(self, 1)))
            },
            "json_is_valid" => truthy(rustg_json_is_valid(&s(self, 0))),
            "url_encode" => Value::str(&url_encode(&s(self, 0))),
            "url_decode" => Value::str(&url_decode(&s(self, 0))),
            "hash_string" => Value::str(&hash(&s(self, 0), s(self, 1).as_bytes()).unwrap_or_default()),
            "hash_file" => {
                let p = s(self, 1);
                let Some(resolved) = self.resolve_standby_read(&p) else {
                    return Ok(Some(Value::str("")));
                };
                if !self.standby_mode {
                    self.ext.sf.io_flush_path(&resolved);
                }
                Value::str(&std::fs::read(&resolved).ok().and_then(|b| hash(&s(self, 0), &b)).unwrap_or_default())
            },
            "decode_base64" => Value::str(&decode_base64(&s(self, 0)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()),
            "decode_base32" => Value::str(&decode_base32(&s(self, 0), s(self, 1).trim() == "1" || s(self, 1).eq_ignore_ascii_case("true")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()),
            "ed25519_generate_secret_key" => Value::str(&base64(&rand::random::<[u8; 32]>())),
            "ed25519_derive_public_key" => ed25519_result(ed25519::derive_public_key(&s(self, 0))),
            "ed25519_sign" => ed25519_result(ed25519::sign(&s(self, 0), s(self, 1).as_bytes())),
            "ed25519_verify" => ed25519_result(ed25519::verify(&s(self, 0), s(self, 1).as_bytes(), &s(self, 2)).map(|valid| valid.to_string())),
            "csprng_chacha20" => Value::str(&rustg_ext::csprng_chacha20(&s(self, 0), &s(self, 1))),
            "prng_chacha20_seeded" => Value::str(&rustg_ext::prng_chacha20_seeded(&s(self, 0), &s(self, 1), &s(self, 2))),
            "toml_encode" => Value::str(&rustg_ext::toml_encode(&s(self, 0))),
            "toml_file_to_json" => {
                let p = s(self, 0);
                let resolved = self.resolve_standby_read(&p);
                let out = match resolved
                    .ok_or_else(|| "file deleted in standby overlay".to_string())
                    .and_then(|target| {
                        if !self.standby_mode {
                            self.ext.sf.io_flush_path(&target);
                        }
                        std::fs::read_to_string(&target).map_err(|e| e.to_string())
                    })
                    .and_then(|t| t.parse::<toml::Table>().map_err(|e| e.to_string()))
                {
                    Ok(t) => serde_json::json!({ "success": true, "content": serde_json::to_string(&t).unwrap_or_default() }),
                    Err(e) => serde_json::json!({ "success": false, "content": e }),
                };
                Value::str(&out.to_string())
            },
            "cnoise_generate" => Value::str(&rustg_ext::cnoise_generate(&s(self, 0), &s(self, 1), &s(self, 2), &s(self, 3), &s(self, 4), &s(self, 5))),
            "noise_get_at_coordinates" => Value::str(&rustg_ext::noise_get_at_coordinates(&s(self, 0), &s(self, 1), &s(self, 2))),
            "noise_poisson_map" => Value::str(&rustg_ext::noise_poisson_map(&s(self, 0), &s(self, 1), &s(self, 2), &s(self, 3))),
            "sanitize_html" => Value::str(&rustg_ext::sanitize_html(&s(self, 0), &s(self, 1), &s(self, 2))),
            "setup_acreplace" | "setup_acreplace_with_options" => {
                let has_options = func == "setup_acreplace_with_options" || a.len() == 4;
                let (first, second, third) = (s(self, 1), s(self, 2), s(self, 3));
                let (patterns, replacements, options) =
                    if !has_options { (&first, &second, None) }
                    else if first.trim_start().starts_with('[')
                        && second.trim_start().starts_with('[')
                        && !third.trim_start().starts_with('[') {
                        (&first, &second, Some(third.as_str()))
                    } else {
                        // Both current tg wrappers and Goon's legacy symbol pass options first.
                        (&second, &third, Some(first.as_str()))
                    };
                match setup_acreplace(patterns, replacements, options) {
                    Ok(program) => {
                        self.ext.ac.insert(s(self, 0), program);
                        Value::str("")
                    }
                    Err(_) => Value::str(""),
                }
            },
            "acreplace" | "acreplace_with_replacements" => {
                let (key, text) = (s(self, 0), s(self, 1));
                match self.ext.ac.get(&key) {
                    Some((ac, replacements)) if func == "acreplace" => {
                        Value::str(&acreplace(ac, &text, replacements))
                    }
                    Some((ac, _)) => {
                        match serde_json::from_str::<Vec<String>>(&s(self, 2)) {
                            Ok(replacements) => Value::str(&acreplace(ac, &text, &replacements)),
                            Err(_) => Value::str(""),
                        }
                    }
                    None => Value::str(""),
                }
            },
            "start_timer" | "time_reset" => {
                self.ext.timers.insert(s(self, 0), Instant::now());
                Value::str("")
            },
            "time_microseconds" | "time_milliseconds" => {
                let t = self.ext.timers.entry(s(self, 0)).or_insert_with(Instant::now).elapsed();
                Value::str(&if func == "time_microseconds" { t.as_micros() } else { t.as_millis() }.to_string())
            },
            "formatted_timestamp" => Value::str(&formatted_timestamp(
                SystemTime::now().into(), &s(self, 0), &s(self, 1)
            ).unwrap_or_default()),
            "unix_timestamp" => Value::str(&format!(
                "{:.6}",
                SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
            )),
            "rg_git_revparse" => Value::str(&crate::rustg_git::read(std::path::Path::new("."), &s(self, 0), None)),
            "rg_git_commit_date" => Value::str(&crate::rustg_git::read(std::path::Path::new("."), &s(self, 0), Some(&s(self, 1)))),
            "rg_git_commit_date_head" => Value::str(&crate::rustg_git::head_date(std::path::Path::new("."), &s(self, 0))),
            "register_nodes_astar" | "pathfinder_update_map_from_json" => {
                Value::str(&self.ext.astar.register(&s(self, 0)))
            },
            "add_node_astar" => Value::str(&self.ext.astar.add(&s(self, 0))),
            "remove_node_astar" => Value::str(&self.ext.astar.remove(&s(self, 0))),
            "generate_path_astar" => Value::str(&self.ext.astar.generate(&s(self, 0), &s(self, 1))),
            "generate_totp" | "totp_generate" => {
                Value::str(&totp(&s(self, 0), &s(self, 1), None, unix_seconds()))
            },
            "generate_totp_tolerance" => {
                Value::str(&totp(&s(self, 0), &s(self, 1), Some(&s(self, 2)), unix_seconds()))
            },
            "totp_verify" => Value::str(&totp_verify(&s(self, 0), &s(self, 1), &s(self, 2), &s(self, 3), unix_seconds())),
            "cuid2" | "cuid2_generate" => Value::str(&cuid2(24)),
            "cuid2_len" | "cuid2_generate_length" => Value::str(
                &s(self, 0).parse::<u16>().ok().map(cuid2).unwrap_or_default()
            ),
            "create_qr_code_png" => {
                let (raw_path, data) = (s(self, 0), s(self, 1));
                let icon_key = icon_cache_key(&raw_path);
                self.snapshot_file_icons(&icon_key);
                let target = self.resolve_standby_write(func, &raw_path, false);
                let result = qr_png(&target, &data);
                if result == target {
                    crate::icons::invalidate(&icon_key);
                    Value::str(&raw_path)
                } else {
                    Value::str(&result)
                }
            },
            "create_qr_code_svg" => Value::str(&qr_svg(&s(self, 0))),
            "iconforge_load_gags_config" | "iconforge_load_gags_config_async" => {
                let (cfg, json, icon) = (s(self, 0), s(self, 1), s(self, 2));
                let gags = self.ext.gags.clone();
                let load = move || iconforge_call(|| gags.load_config(&cfg, &json, &icon));
                if func.ends_with("_async") {
                    self.start_rustg_job(load)
                } else {
                    Value::str(&load())
                }
            },
            "iconforge_generate_headless" => {
                let (raw_path, sprites, flatten) = (s(self, 0), s(self, 1), s(self, 2));
                let icon_key = icon_cache_key(&raw_path);
                self.snapshot_file_icons(&icon_key);
                let path = if self.standby_mode && crate::standby::overlay_active() {
                    crate::standby::overlay_write_path(Path::new(&raw_path))
                        .unwrap_or_else(|| crate::standby::abort_standby(&format!("iconforge_generate_headless:{raw_path}")))
                        .to_string_lossy()
                        .into_owned()
                } else {
                    raw_path.clone()
                };
                use iconforge::core::spritesheet::{spritesheet_from_universal_icons_str, SpritesheetResult};
                let mut result = catch_iconforge_panic(|| gags::with_cache(|| {
                    spritesheet_from_universal_icons_str(&path, &sprites, &flatten)
                })).unwrap_or_else(|error| SpritesheetResult {
                    file_path: None,
                    width: None,
                    height: None,
                    error: Some(error),
                });
                if self.standby_mode && result.file_path.is_some() {
                    result.file_path = Some(raw_path.clone());
                }
                crate::icons::invalidate(&icon_key);
                Value::str(&serde_json::to_string(&result).unwrap_or_else(|_| {
                    r#"{"error":"Serde serialization error"}"#.into()
                }))
            },
            "iconforge_generate" | "iconforge_generate_async" | "iconforge_cache_valid" | "iconforge_cache_valid_async" => {
                let mut inputs: Vec<String> = (0..if func.contains("cache_valid") { 3 } else { 6 }).map(|i| s(self, i)).collect();
                let cache = func.contains("cache_valid");
                if !cache && self.standby_mode && crate::standby::overlay_active() {
                    let staged = crate::standby::overlay_write_dir(Path::new(&inputs[0]))
                        .unwrap_or_else(|| crate::standby::abort_standby(&format!("iconforge_generate:{}", inputs[0])));
                    let mut dir_s = staged.to_string_lossy().into_owned();
                    if !dir_s.ends_with('/') {
                        dir_s.push('/');
                    }
                    inputs[0] = dir_s;
                }
                let run = move || {
                    iconforge_call(|| gags::with_cache(|| {
                        let result = if cache {
                            iconforge::core::spritesheet::cache_valid(&inputs[0], &inputs[1], &inputs[2])
                        } else {
                            iconforge::core::spritesheet::spritesheet_multisize_from_universal_icons_str(
                                &inputs[0], &inputs[1], &inputs[2], &inputs[3], &inputs[4], &inputs[5])
                        };
                        result.unwrap_or_else(|e| e.to_string())
                    }))
                };
                if func.ends_with("_async") {
                    self.start_rustg_job(run)
                } else { Value::str(&run()) }
            },
            "sql_connect_pool" => {
                let options = s(self, 0);
                Value::str(&self.ext.sql.connect(&options))
            },
            "sql_connected" | "sql_disconnect_pool" => {
                let handle = s(self, 0);
                Value::str(&self.ext.sql.status(&handle, func == "sql_disconnect_pool"))
            },
            "sql_query_blocking" | "sql_query_async" => {
                let query = self.ext.sql.query(&s(self, 0), s(self, 1), s(self, 2));
                if func == "sql_query_async" { self.start_rustg_job(query) } else { Value::str(&query()) }
            },
            "http_check_request" | "iconforge_check" | "sql_check_query" => {
                self.check_rustg_job(&s(self, 0))
            },
            "iconforge_gags" | "iconforge_gags_async" => {
                let (cfg, colors, raw_out) = (s(self, 0), s(self, 1), s(self, 2));
                let icon_key = icon_cache_key(&raw_out);
                self.snapshot_file_icons(&icon_key);
                let output = if self.standby_mode && crate::standby::overlay_active() {
                    crate::standby::overlay_write_path(Path::new(&raw_out))
                        .unwrap_or_else(|| crate::standby::abort_standby(&format!("iconforge_gags:{raw_out}")))
                        .to_string_lossy()
                        .into_owned()
                } else {
                    raw_out.clone()
                };
                let gags = self.ext.gags.clone();
                let run = move || iconforge_call(|| gags.render_to_dmi(&cfg, &colors, &output));
                if func.ends_with("_async") {
                    self.start_rustg_job_with_output(Some(icon_key.into_owned()), run)
                } else {
                    let result = run();
                    crate::icons::invalidate(&icon_key);
                    Value::str(&result)
                }
            },
            "iconforge_cleanup" => Value::str(gags::cleanup()),
            "dmi_strip_metadata" => {
                let raw_path = s(self, 0);
                let icon_key = icon_cache_key(&raw_path);
                self.snapshot_file_icons(&icon_key);
                let target = self.resolve_standby_write(func, &raw_path, true);
                let result = lodepng::decode32_file(&target)
                    .and_then(|image| lodepng::encode32_file(&target, &image.buffer, image.width, image.height));
                match result {
                    Ok(()) => {
                        crate::icons::invalidate(&icon_key);
                        Value::str("")
                    }
                    Err(e) => Value::str(&e.to_string()),
                }
            },
            "dmi_icon_states" => {
                let p = s(self, 0);
                let out = self
                    .resolve_standby_read(&p)
                    .map(|resolved| crate::icons::disk_state_names(&resolved.to_string_lossy()))
                    .unwrap_or_default();
                Value::str(&serde_json::to_string(&out).unwrap())
            },
            "dmi_create_png" => {
                let raw_path = s(self, 0);
                let icon_key = icon_cache_key(&raw_path);
                self.snapshot_file_icons(&icon_key);
                let target = self.resolve_standby_write(func, &raw_path, false);
                let res = rustg_ext::dmi_create_png(&target, &s(self, 1), &s(self, 2), &s(self, 3));
                if res.is_empty() {
                    crate::icons::invalidate(&icon_key);
                }
                Value::str(&res)
            },
            "dmi_resize_png" => {
                let raw_path = s(self, 0);
                let icon_key = icon_cache_key(&raw_path);
                self.snapshot_file_icons(&icon_key);
                let target = self.resolve_standby_write(func, &raw_path, true);
                let res = rustg_ext::dmi_resize_png(&target, &s(self, 1), &s(self, 2), &s(self, 3));
                if res.is_empty() {
                    crate::icons::invalidate(&icon_key);
                }
                Value::str(&res)
            },
            "dmi_inject_metadata" => {
                let raw_path = s(self, 0);
                let icon_key = icon_cache_key(&raw_path);
                self.snapshot_file_icons(&icon_key);
                let target = self.resolve_standby_write(func, &raw_path, true);
                let res = rustg_ext::dmi_inject_metadata(&target, &s(self, 1));
                if res.is_empty() {
                    crate::icons::invalidate(&icon_key);
                }
                Value::str(&res)
            },
            "dmi_read_metadata" => {
                let p = s(self, 0);
                let out = self
                    .resolve_standby_read(&p)
                    .map(|resolved| rustg_ext::dmi_read_metadata_json(&resolved.to_string_lossy()))
                    .unwrap_or_default();
                Value::str(&out)
            },
        )))
    }
}

thread_local! {
    static RUSTG_LOGS: RefCell<HashMap<std::path::PathBuf, std::fs::File>> = RefCell::default();
}

// rust-g 6.2.0 counts containers (including empty ones) after parsing, so
// overwritten duplicate keys do not contribute. DM json_decode has its own limit.
fn rustg_json_is_valid(input: &str) -> bool {
    const MAX_CONTAINERS: usize = 7;
    fn fits(value: &Json, depth: usize) -> bool {
        match value {
            Json::Array(items) => depth < MAX_CONTAINERS && items.iter().all(|v| fits(v, depth + 1)),
            Json::Object(fields) => depth < MAX_CONTAINERS && fields.values().all(|v| fits(v, depth + 1)),
            _ => true,
        }
    }
    serde_json::from_str::<Json>(input).is_ok_and(|value| fits(&value, 0))
}

fn icon_cache_key(path: &str) -> std::borrow::Cow<'_, str> {
    if path.contains('\\') {
        std::borrow::Cow::Owned(path.replace('\\', "/"))
    } else {
        std::borrow::Cow::Borrowed(path)
    }
}

fn rustg_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn write_rustg_file(path: &Path, data: &str) -> io::Result<()> {
    let parent = rustg_parent(path);
    std::fs::create_dir_all(parent)?;
    #[cfg(unix)]
    let mut temporary = {
        use std::os::unix::fs::PermissionsExt;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o666))
            .tempfile_in(parent)?
    };
    #[cfg(not(unix))]
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(data.as_bytes())?;
    // Defer fsync to clean shutdown / explicit Flush to avoid tick-thread btrfs stalls
    // while still guaranteeing atomic inode replacement with zero partial reads.
    temporary.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn open_rustg_append(path: &Path) -> io::Result<std::fs::File> {
    std::fs::create_dir_all(rustg_parent(path))?;
    std::fs::OpenOptions::new().append(true).create(true).open(path)
}

fn write_rustg_log(path: &Path, data: &str, formatted: bool) -> io::Result<()> {
    RUSTG_LOGS.with(|logs| {
        use std::collections::hash_map::Entry;
        let mut logs = logs.borrow_mut();
        let file = match logs.entry(path.to_owned()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(open_rustg_append(path)?),
        };
        if !formatted {
            return file.write_all(data.as_bytes());
        }
        let now: DateTime<Utc> = SystemTime::now().into();
        let mut lines = data.split('\n');
        writeln!(file, "[{}] {}", now.format("%F %T%.3f"), lines.next().unwrap_or_default())?;
        for line in lines {
            writeln!(file, " - {line}")?;
        }
        Ok(())
    })
}

fn roll_dice(expression: &str) -> Result<i64, &'static str> {
    const INVALID: &str = "Invalid dice expression";
    // A sum of integer constants and NdM terms. The full caith grammar is
    // available through an external rust-g installation.
    let expression = expression.trim();
    let mut total = 0i64;
    let mut remaining_dice = 100_000u32;
    let mut cursor = expression;
    loop {
        let (negative, term) = match cursor.as_bytes().first() {
            Some(b'-') => (true, &cursor[1..]),
            Some(b'+') => (false, &cursor[1..]),
            _ => (false, cursor),
        };
        let end = term.find(['+', '-']).unwrap_or(term.len());
        let value = term[..end].trim();
        let value = if let Some((count, sides)) = value.split_once(['d', 'D']) {
            let count = if count.is_empty() { 1 } else { count.parse().map_err(|_| INVALID)? };
            let sides: u32 = sides.parse().map_err(|_| INVALID)?;
            remaining_dice = remaining_dice.checked_sub(count).ok_or("Too many dice")?;
            if count == 0 || sides == 0 {
                return Err(INVALID);
            }
            (0..count).map(|_| i64::from(crate::natives::rand_below(sides)) + 1).sum()
        } else {
            value.parse::<i64>().map_err(|_| INVALID)?
        };
        total = if negative { total.checked_sub(value) } else { total.checked_add(value) }.ok_or(INVALID)?;
        cursor = &term[end..];
        if cursor.is_empty() {
            return Ok(total);
        }
    }
}

fn ed25519_result(result: Result<String, String>) -> Value {
    Value::str(&result.unwrap_or_else(|error| format!("ERROR: {error}")))
}

mod ed25519 {
    use super::{base64, decode_base64, Digest, Sha512};

    pub(super) fn derive_public_key(seed: &str) -> Result<String, String> {
        let (secret, _) = expand_seed(&decode(seed, "secret key")?);
        Ok(base64(&Point::BASE.mul(secret).encode()))
    }

    pub(super) fn sign(seed: &str, message: &[u8]) -> Result<String, String> {
        let (secret, prefix) = expand_seed(&decode(seed, "secret key")?);
        let public_key = Point::BASE.mul(secret).encode();
        let nonce = hash_scalar(&[&prefix, message]);
        let r = Point::BASE.mul(nonce).encode();
        let challenge = hash_scalar(&[&r, &public_key, message]);
        let s = nonce.add(challenge.mul(secret)).to_bytes();
        let mut signature = [0; 64];
        signature[..32].copy_from_slice(&r);
        signature[32..].copy_from_slice(&s);
        Ok(base64(&signature))
    }

    pub(super) fn verify(
        public_key: &str,
        message: &[u8],
        signature: &str,
    ) -> Result<bool, String> {
        let key_bytes = decode(public_key, "public key")?;
        let key = Point::decode(key_bytes)
            .ok_or_else(|| "signature error: Cannot decompress Edwards point".to_owned())?;
        let signature = decode::<64>(signature, "signature")?;
        let r_bytes = signature[..32].try_into().unwrap();
        let s = Scalar(words(&signature[32..].try_into().unwrap()));
        Ok(Point::decode(r_bytes).is_some_and(|r| {
            if s.reduce_once().0 != s.0 || key.is_small_order() || r.is_small_order() {
                return false;
            }
            // Use the uncofactored equation and canonical R encoding, like verify_strict.
            let challenge = hash_scalar(&[&r_bytes, &key_bytes, message]);
            Point::BASE.mul(s).add(key.mul(challenge).negate()).encode() == r_bytes
        }))
    }

    fn decode<const N: usize>(input: &str, kind: &str) -> Result<[u8; N], String> {
        // The shared decoder is permissive about spare bits. rust-g's standard
        // Base64 also requires canonical padding and reports the malformed byte.
        let bytes = input.as_bytes();
        let invalid = |index| format!("Invalid symbol {}, offset {index}.", bytes[index]);
        let suffix = bytes.len().saturating_sub(1) / 4 * 4;
        if bytes.len() % 4 == 1
            && !bytes.last().unwrap().is_ascii_alphanumeric()
            && !matches!(bytes.last(), Some(b'+' | b'/' | b'='))
        {
            return Err(invalid(bytes.len() - 1));
        }
        let mut padding = None;
        for (index, &byte) in bytes.iter().enumerate() {
            match byte {
                b'=' if index >= suffix + 2 => {
                    padding.get_or_insert(index);
                }
                _ if padding.is_some() => return Err(invalid(padding.unwrap())),
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' => {}
                _ => return Err(invalid(index)),
            }
        }
        if bytes.len() % 4 == 1 {
            return Err(format!("Invalid input length: {}", bytes.len()));
        }
        let decoded = decode_base64(input).ok_or_else(|| "Invalid padding".to_owned())?;
        if let Some(index) = padding {
            let last = index - 1;
            if base64(&decoded).as_bytes()[last] != bytes[last] {
                return Err(format!(
                    "Invalid last symbol {}, offset {last}.",
                    bytes[last]
                ));
            }
        }
        decoded.try_into().map_err(|bytes: Vec<u8>| {
            format!(
                "Invalid ed25519 {kind} length: expected {N} bytes, got {}.",
                bytes.len()
            )
        })
    }

    fn expand_seed(seed: &[u8; 32]) -> (Scalar, [u8; 32]) {
        let mut digest = Sha512::digest(seed);
        digest[0] &= 248;
        digest[31] &= 63;
        digest[31] |= 64;
        (
            Scalar::from_wide(&digest[..32]),
            digest[32..].try_into().unwrap(),
        )
    }

    fn hash_scalar(parts: &[&[u8]]) -> Scalar {
        let mut hash = Sha512::new();
        for part in parts {
            hash.update(part);
        }
        Scalar::from_wide(&hash.finalize())
    }

    fn words(bytes: &[u8; 32]) -> [u64; 4] {
        std::array::from_fn(|i| u64::from_le_bytes(bytes[8 * i..8 * (i + 1)].try_into().unwrap()))
    }

    fn bytes(words: [u64; 4]) -> [u8; 32] {
        let mut bytes = [0; 32];
        for (chunk, word) in bytes.chunks_exact_mut(8).zip(words) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        bytes
    }

    // With a bit in {0, 1}, select without indexing or branching on that bit.
    fn select<const N: usize>(a: [u64; N], b: [u64; N], bit: u64) -> [u64; N] {
        let mask = 0u64.wrapping_sub(bit);
        std::array::from_fn(|i| a[i] ^ ((a[i] ^ b[i]) & mask))
    }

    // Scalar arithmetic modulo the order L of the base point (RFC 8032 §5.1).
    #[derive(Clone, Copy)]
    struct Scalar([u64; 4]);

    impl Scalar {
        const ORDER: [u64; 4] = [0x5812631a5cf5d3ed, 0x14def9dea2f79cd6, 0, 1 << 60];

        fn reduce_once(self) -> Self {
            let mut borrow = false;
            let reduced = std::array::from_fn(|i| {
                let (word, first) = self.0[i].overflowing_sub(Self::ORDER[i]);
                let (word, second) = word.overflowing_sub(u64::from(borrow));
                borrow = first | second;
                word
            });
            Self(select(reduced, self.0, u64::from(borrow)))
        }

        fn from_wide(input: &[u8]) -> Self {
            let mut scalar = Self([0; 4]);
            for &byte in input.iter().rev() {
                for i in (0..8).rev() {
                    scalar = scalar
                        .add(scalar)
                        .add(Self([u64::from(byte >> i & 1), 0, 0, 0]));
                }
            }
            scalar
        }

        fn add(self, rhs: Self) -> Self {
            // Both operands are reduced, so the sum is below 2L and fits in 254 bits.
            let mut carry = 0;
            let sum = std::array::from_fn(|i| {
                let word = u128::from(self.0[i]) + u128::from(rhs.0[i]) + carry;
                carry = word >> 64;
                word as u64
            });
            Self(sum).reduce_once()
        }

        fn mul(self, rhs: Self) -> Self {
            let mut product = Self([0; 4]);
            let mut multiple = self;
            for i in 0..253 {
                let sum = product.add(multiple);
                product = Self(select(product.0, sum.0, rhs.bit(i)));
                multiple = multiple.add(multiple);
            }
            product
        }

        fn bit(self, i: usize) -> u64 {
            self.0[i / 64] >> (i % 64) & 1
        }

        fn to_bytes(self) -> [u8; 32] {
            bytes(self.0)
        }
    }

    // Field elements modulo p = 2^255 - 19 in five little-endian radix-2^51 limbs.
    #[derive(Clone, Copy)]
    struct Field([u64; 5]);

    impl Field {
        const MASK: u64 = (1 << 51) - 1;
        const P: [u64; 5] = [
            Self::MASK - 18,
            Self::MASK,
            Self::MASK,
            Self::MASK,
            Self::MASK,
        ];
        const ZERO: Self = Self([0; 5]);
        const ONE: Self = Self([1, 0, 0, 0, 0]);
        // Edwards d = -121665 / 121666 and sqrt(-1) = 2^((p-1)/4).
        const D: Self = Self([
            929955233495203,
            466365720129213,
            1662059464998953,
            2033849074728123,
            1442794654840575,
        ]);
        const SQRT_M1: Self = Self([
            1718705420411056,
            234908883556509,
            2233514472574048,
            2117202627021982,
            765476049583133,
        ]);

        fn normalize(mut limbs: [u128; 5]) -> Self {
            // Carry across the radix boundary and fold 2^255 back as 19.
            // Multiplication yields at most 109 bits per limb. The first pass folds
            // a wide carry, the second folds at most one, and the third clears any spill.
            for _ in 0..3 {
                for i in 0..4 {
                    limbs[i + 1] += limbs[i] >> 51;
                    limbs[i] &= u128::from(Self::MASK);
                }
                limbs[0] += 19 * (limbs[4] >> 51);
                limbs[4] &= u128::from(Self::MASK);
            }
            Self(limbs.map(|limb| limb as u64))
        }

        fn add(self, rhs: Self) -> Self {
            Self::normalize(std::array::from_fn(|i| u128::from(self.0[i] + rhs.0[i])))
        }

        fn sub(self, rhs: Self) -> Self {
            Self::normalize(std::array::from_fn(|i| {
                u128::from(self.0[i] + 2 * Self::P[i] - rhs.0[i])
            }))
        }

        fn mul(self, rhs: Self) -> Self {
            let mut product = [0; 5];
            for i in 0..5 {
                for j in 0..5 {
                    let term = u128::from(self.0[i]) * u128::from(rhs.0[j]);
                    if i + j < 5 {
                        product[i + j] += term;
                    } else {
                        product[i + j - 5] += 19 * term;
                    }
                }
            }
            Self::normalize(product)
        }

        fn square(self) -> Self {
            self.mul(self)
        }

        // Both exponents have all their bits set above the low byte.
        fn pow(self, bits: usize, low_byte: u8) -> Self {
            let mut power = Self::ONE;
            for i in (0..bits).rev() {
                power = power.square();
                if i >= 8 || low_byte >> i & 1 != 0 {
                    power = power.mul(self);
                }
            }
            power
        }

        fn from_bytes(input: &[u8; 32]) -> Self {
            let [a, b, c, d] = words(input);
            Self(
                [
                    a,
                    (a >> 51) | (b << 13),
                    (b >> 38) | (c << 26),
                    (c >> 25) | (d << 39),
                    d >> 12,
                ]
                .map(|word| word & Self::MASK),
            )
        }

        fn to_bytes(self) -> [u8; 32] {
            let mut borrow = 0;
            let reduced = std::array::from_fn(|i| {
                let limb = self.0[i].wrapping_sub(Self::P[i] + borrow);
                borrow = limb >> 63;
                limb & Self::MASK
            });
            let [a, b, c, d, e] = select(reduced, self.0, borrow);
            bytes([
                a | (b << 51),
                (b >> 13) | (c << 38),
                (c >> 26) | (d << 25),
                (d >> 39) | (e << 12),
            ])
        }
    }

    // Extended Edwards coordinates, with x = X/Z, y = Y/Z, and XY = ZT.
    #[derive(Clone, Copy)]
    struct Point {
        x: Field,
        y: Field,
        z: Field,
        t: Field,
    }

    impl Point {
        const IDENTITY: Self = Self {
            x: Field::ZERO,
            y: Field::ONE,
            z: Field::ONE,
            t: Field::ZERO,
        };
        // The base point has y = 4/5 and even x.
        const BASE: Self = Self {
            x: Field([
                1738742601995546,
                1146398526822698,
                2070867633025821,
                562264141797630,
                587772402128613,
            ]),
            y: Field([
                1801439850948184,
                1351079888211148,
                450359962737049,
                900719925474099,
                1801439850948198,
            ]),
            z: Field::ONE,
            t: Field([
                1841354044333475,
                16398895984059,
                755974180946558,
                900171276175154,
                1821297809914039,
            ]),
        };

        fn add(self, rhs: Self) -> Self {
            // Complete addition formula from RFC 8032 §5.1.4.
            let a = self.y.sub(self.x).mul(rhs.y.sub(rhs.x));
            let b = self.y.add(self.x).mul(rhs.y.add(rhs.x));
            let c = self.t.mul(rhs.t).mul(Field::D.add(Field::D));
            let zz = self.z.mul(rhs.z);
            let d = zz.add(zz);
            let e = b.sub(a);
            let f = d.sub(c);
            let g = d.add(c);
            let h = b.add(a);
            Self {
                x: e.mul(f),
                y: g.mul(h),
                z: f.mul(g),
                t: e.mul(h),
            }
        }

        fn negate(self) -> Self {
            Self {
                x: Field::ZERO.sub(self.x),
                t: Field::ZERO.sub(self.t),
                ..self
            }
        }

        fn mul(self, scalar: Scalar) -> Self {
            let mut point = Self::IDENTITY;
            for i in (0..253).rev() {
                let double = point.add(point);
                let sum = double.add(self);
                let bit = scalar.bit(i);
                point = Self {
                    x: Field(select(double.x.0, sum.x.0, bit)),
                    y: Field(select(double.y.0, sum.y.0, bit)),
                    z: Field(select(double.z.0, sum.z.0, bit)),
                    t: Field(select(double.t.0, sum.t.0, bit)),
                };
            }
            point
        }

        fn is_small_order(self) -> bool {
            let twice = self.add(self);
            let four = twice.add(twice);
            let eight = four.add(four);
            eight.x.to_bytes() == [0; 32] && eight.y.sub(eight.z).to_bytes() == [0; 32]
        }

        fn encode(self) -> [u8; 32] {
            let inverse = self.z.pow(255, 0xeb); // p - 2
            let mut y = self.y.mul(inverse).to_bytes();
            y[31] |= (self.x.mul(inverse).to_bytes()[0] & 1) << 7;
            y
        }

        fn decode(input: [u8; 32]) -> Option<Self> {
            // Match rust-g's dalek public-key decoder, which reduces y modulo p.
            let y = Field::from_bytes(&input);
            let yy = y.square();
            let u = yy.sub(Field::ONE);
            let v = Field::D.mul(yy).add(Field::ONE);
            let v3 = v.square().mul(v);
            let v7 = v3.square().mul(v);
            // Recover x from y using the square-root ratio in RFC 8032 §5.1.3.
            let mut x = u.mul(v3).mul(u.mul(v7).pow(252, 0xfd)); // (p - 5) / 8
            let check = v.mul(x.square()).to_bytes();
            if check != u.to_bytes() {
                if check != Field::ZERO.sub(u).to_bytes() {
                    return None;
                }
                x = x.mul(Field::SQRT_M1);
            }
            if x.to_bytes()[0] & 1 != input[31] >> 7 {
                x = Field::ZERO.sub(x);
            }
            Some(Self {
                x,
                y,
                z: Field::ONE,
                t: x.mul(y),
            })
        }
    }
}

fn iconforge_call(run: impl FnOnce() -> String + std::panic::UnwindSafe) -> String {
    catch_iconforge_panic(run).unwrap_or_else(|error| error)
}

fn catch_iconforge_panic<T>(run: impl FnOnce() -> T + std::panic::UnwindSafe) -> Result<T, String> {
    std::panic::catch_unwind(run).map_err(|panic| {
        let message = panic.downcast_ref::<&str>().copied()
            .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("Failed to stringify panic! Check rustg-panic.log!");
        format!("Panic during function execution: {message}")
    })
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(untagged)]
enum ByondBool {
    Bool(bool),
    Number(u8),
    #[default]
    Missing,
}

impl ByondBool {
    fn enabled(self) -> bool {
        match self {
            Self::Bool(value) => value,
            Self::Number(value) => value != 0,
            Self::Missing => false,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AcOptions {
    anchored: ByondBool,
    ascii_case_insensitive: ByondBool,
    match_kind: String,
}

fn setup_acreplace(
    patterns: &str,
    replacements: &str,
    options: Option<&str>,
) -> Result<(AhoCorasick, Vec<String>), String> {
    let patterns: Vec<String> = serde_json::from_str(patterns).map_err(|e| e.to_string())?;
    let replacements: Vec<String> = serde_json::from_str(replacements).map_err(|e| e.to_string())?;
    let options: AcOptions = match options {
        Some(options) => serde_json::from_str(options).map_err(|e| e.to_string())?,
        None => AcOptions::default(),
    };
    let match_kind = match options.match_kind.as_str() {
        "LeftmostFirst" => MatchKind::LeftmostFirst,
        "LeftmostLongest" => MatchKind::LeftmostLongest,
        _ => MatchKind::Standard,
    };
    let matcher = AhoCorasick::builder()
        .start_kind(if options.anchored.enabled() {
            aho_corasick::StartKind::Anchored
        } else {
            aho_corasick::StartKind::Unanchored
        })
        .match_kind(match_kind)
        .ascii_case_insensitive(options.ascii_case_insensitive.enabled())
        .build(patterns)
        .map_err(|e| e.to_string())?;
    Ok((matcher, replacements))
}

fn acreplace(matcher: &AhoCorasick, text: &str, replacements: &[String]) -> String {
    if matcher.patterns_len() != replacements.len() {
        return String::new();
    }
    if matcher.start_kind() == aho_corasick::StartKind::Anchored {
        let input = Input::new(text).anchored(aho_corasick::Anchored::Yes);
        return match matcher.find(input) {
            Some(hit) => format!("{}{}", replacements[hit.pattern().as_usize()], &text[hit.end()..]),
            None => text.to_owned(),
        };
    }
    matcher.replace_all(text, replacements)
}

fn unix_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn formatted_timestamp(now: DateTime<Utc>, format: &str, offset: &str) -> Option<String> {
    use std::fmt::Write;
    let seconds = if offset.is_empty() {
        local_utc_offset(now)?
    } else {
        offset.parse::<i32>().ok()?.checked_mul(3600)?
    };
    let zone = FixedOffset::east_opt(seconds)?;
    let mut result = String::new();
    write!(result, "{}", now.with_timezone(&zone).format(format)).ok()?;
    Some(result)
}

#[cfg(target_os = "linux")]
fn local_utc_offset(now: DateTime<Utc>) -> Option<i32> {
    let timestamp: libc::time_t = now.timestamp().try_into().ok()?;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
    // localtime_r initializes tm on success, using the offset at this instant.
    unsafe {
        if libc::localtime_r(&timestamp, tm.as_mut_ptr()).is_null() {
            return None;
        }
        tm.assume_init().tm_gmtoff.try_into().ok()
    }
}

#[cfg(target_os = "windows")]
fn local_utc_offset(now: DateTime<Utc>) -> Option<i32> {
    use chrono::{Datelike, Timelike};
    #[repr(C)]
    #[derive(Default)]
    struct WindowsTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn SystemTimeToTzSpecificLocalTimeEx(
            timezone: *const std::ffi::c_void,
            utc: *const WindowsTime,
            local: *mut WindowsTime,
        ) -> i32;
    }
    let utc = WindowsTime {
        year: now.year().try_into().ok()?,
        month: now.month() as u16,
        day: now.day() as u16,
        hour: now.hour() as u16,
        minute: now.minute() as u16,
        second: now.second() as u16,
        ..WindowsTime::default()
    };
    let mut local = WindowsTime::default();
    // A null timezone asks Windows to use the system timezone and DST rules.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &utc, &mut local) } == 0 {
        return None;
    }
    let local = chrono::NaiveDate::from_ymd_opt(local.year.into(), local.month.into(), local.day.into())?
        .and_hms_opt(local.hour.into(), local.minute.into(), local.second.into())?;
    i32::try_from(local.and_utc().timestamp() - now.timestamp()).ok()
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn local_utc_offset(_now: DateTime<Utc>) -> Option<i32> {
    Some((super::time::timezone_hours() * 3600.0).round() as i32)
}

const WORLEY_RANGE: usize = 4;
type NoisePoint = (usize, usize);

fn worley_generate(args: &[String; 6]) -> Option<String> {
    let region = args[0].parse::<i32>().ok()?;
    let threshold = args[1].parse::<f32>().ok()?;
    let chance = args[2].parse::<usize>().ok()?.min(100);
    let size = args[3].parse::<usize>().ok()?;
    let min = args[4].parse::<u32>().ok()?.max(1);
    let max = args[5].parse::<u32>().ok()?.max(min);
    if region <= 0 {
        return None;
    }
    if size == 0 {
        return Some(String::new());
    }
    let region = region as usize;
    let width = size.div_ceil(region);
    let area = size.checked_mul(size)?;
    let mut grid = Vec::new();
    grid.try_reserve_exact(area).ok()?;
    grid.resize(area, b'0');

    let mut rng = rand::rng();
    let mut skipped = 0;
    let mut regions = Vec::with_capacity(width * width);
    for x in 0..width {
        for y in 0..width {
            if skipped < WORLEY_RANGE && !rng.random_bool(chance as f64 / 100.0) {
                skipped += 1;
                regions.push(Vec::new());
                continue;
            }
            skipped = 0;
            let amount = if min == max { min } else { rng.random_range(min..max) };
            let mut points = HashSet::default();
            for _ in 0..amount {
                let px = x * region + rng.random_range(0..region);
                let py = y * region + rng.random_range(0..region);
                points.insert((px, py));
            }
            regions.push(points.into_iter().collect::<Vec<_>>());
        }
    }

    grid.par_chunks_mut(size * region.min(size)).enumerate().for_each(|(rx, rows)| {
        for ry in 0..width {
            let mut points = Vec::new();
            // Stock starts with [-4, +4), widening only if there are fewer than two nodes.
            for range in std::iter::once(WORLEY_RANGE).chain(6..=37) {
                points.clear();
                for x in rx.saturating_sub(range)..(rx + range).min(width) {
                    for y in ry.saturating_sub(range)..(ry + range).min(width) {
                        points.extend_from_slice(&regions[x * width + y]);
                    }
                }
                if points.len() >= 2 || range >= width {
                    break;
                }
            }
            if points.len() < 2 {
                continue;
            }
            for (local_x, row) in rows.chunks_mut(size).enumerate() {
                let x = rx * region + local_x;
                let start_y = ry * region;
                for (y, cell) in row.iter_mut().enumerate().take(start_y.saturating_add(region)).skip(start_y) {
                    if worley_cell(x, y, &points, threshold) {
                        *cell = b'1';
                    }
                }
            }
        }
    });
    String::from_utf8(grid).ok()
}

fn worley_cell(x: usize, y: usize, points: &[NoisePoint], threshold: f32) -> bool {
    let mut first = (usize::MAX, 0u64);
    let mut second = first;
    // Rank by Manhattan distance, then compare the selected Euclidean distances.
    for &(px, py) in points {
        let (dx, dy) = (x.abs_diff(px), y.abs_diff(py));
        let rank = dx + dy;
        if rank >= second.0 {
            continue;
        }
        let dx = dx as u64;
        let dy = dy as u64;
        let candidate = (rank, dx * dx + dy * dy);
        if rank < first.0 {
            second = first;
            first = candidate;
        } else {
            second = candidate;
        }
    }
    (second.1 as f32).sqrt() - (first.1 as f32).sqrt() > threshold
}

#[derive(Deserialize)]
struct AstarNode {
    unique_id: usize,
    x: usize,
    y: usize,
    z: usize,
    connected_nodes_id: Vec<usize>,
}

impl AstarNode {
    fn distance(&self, other: &Self) -> usize {
        let x = self.x.abs_diff(other.x) as u128;
        let y = self.y.abs_diff(other.y) as u128;
        let distance = (x * x).saturating_add(y * y).isqrt();
        usize::try_from(distance).unwrap_or(usize::MAX)
    }
}

#[derive(Default)]
pub(super) struct AstarGraph(Vec<Option<AstarNode>>);

struct PathCandidate {
    id: usize,
    cost: usize,
    estimate: usize,
}

impl Ord for PathCandidate {
    fn cmp(&self, other: &Self) -> Ordering {
        other.estimate.cmp(&self.estimate).then_with(|| self.cost.cmp(&other.cost))
    }
}

impl PartialEq for PathCandidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for PathCandidate {}

impl PartialOrd for PathCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl AstarGraph {
    fn register(&mut self, input: &str) -> String {
        let nodes: Vec<AstarNode> = match serde_json::from_str(input) {
            Ok(nodes) => nodes,
            Err(e) => return e.to_string(),
        };
        if nodes.iter().enumerate().any(|(index, node)| index != node.unique_id) {
            return "Nodes were not correctly indexed".into();
        }
        self.0.extend(nodes.into_iter().map(Some));
        "1".into()
    }

    fn add(&mut self, input: &str) -> String {
        let node: AstarNode = match serde_json::from_str(input) {
            Ok(node) => node,
            Err(e) => return e.to_string(),
        };
        if node.unique_id != self.0.len() {
            return "Nodes were not correctly indexed".into();
        }
        for id in &node.connected_nodes_id {
            if let Some(Some(neighbor)) = self.0.get_mut(*id) {
                neighbor.connected_nodes_id.push(node.unique_id);
            }
        }
        self.0.push(Some(node));
        "1".into()
    }

    fn remove(&mut self, id: &str) -> String {
        let id = match id.parse::<usize>() {
            Ok(id) => id,
            Err(e) => return e.to_string(),
        };
        let Some(node) = self.0.get_mut(id).and_then(Option::take) else {
            return "Node was not found".into();
        };
        for id in node.connected_nodes_id {
            if let Some(Some(neighbor)) = self.0.get_mut(id) {
                neighbor.connected_nodes_id.retain(|&link| link != node.unique_id);
            }
        }
        "1".into()
    }

    fn generate(&self, from: &str, to: &str) -> String {
        let (Ok(from), Ok(to)) = (from.parse(), to.parse()) else {
            return "Invalid arguments".into();
        };
        match self.find_path(from, to) {
            Ok(path) => serde_json::to_string(&path).unwrap_or_else(|_| "Cannot serialize path".into()),
            Err(e) => e.into(),
        }
    }

    fn find_path(&self, from: usize, to: usize) -> Result<Vec<usize>, &'static str> {
        let node = |id| self.0.get(id).and_then(Option::as_ref);
        let start = node(from).ok_or("Starting node not found")?;
        let goal = node(to).ok_or("Goal node not found")?;
        if goal.z != start.z {
            return Err("No path found");
        }
        let mut open = BinaryHeap::from([PathCandidate { id: from, cost: 0, estimate: 0 }]);
        let mut parents = HashMap::default();
        parents.insert(from, (None, 0));
        while let Some(PathCandidate { id, cost, .. }) = open.pop() {
            let current = node(id).unwrap();
            if current.distance(goal) == 0 {
                let mut path = vec![current.unique_id];
                let mut cursor = id;
                while let Some(parent) = parents[&cursor].0 {
                    path.push(node(parent).unwrap().unique_id);
                    cursor = parent;
                }
                return Ok(path);
            }
            if cost > parents[&id].1 {
                continue;
            }
            for &next in &current.connected_nodes_id {
                let Some(neighbor) = node(next) else { continue };
                let next_cost = cost.saturating_add(current.distance(neighbor));
                if parents.get(&next).is_some_and(|entry| entry.1 <= next_cost) {
                    continue;
                }
                parents.insert(next, (Some(id), next_cost));
                open.push(PathCandidate {
                    id: next,
                    cost: next_cost,
                    estimate: next_cost.saturating_add(neighbor.distance(goal)),
                });
            }
        }
        Err("No path found")
    }
}

#[derive(Default)]
pub(super) struct RedisQueue {
    queue: Option<RedisEndpoint>,
    pubsub: RedisPubSub,
}

struct RedisEndpoint {
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
    database: i64,
}

impl RedisEndpoint {
    fn parse(url: &str) -> Result<Self, String> {
        let invalid = || "Redis URL did not parse- InvalidClientConfig".to_owned();
        let body = url.strip_prefix("redis://").ok_or_else(invalid)?;
        let body = body.split(['?', '#']).next().unwrap_or_default();
        let (authority, path) = body.split_once('/').unwrap_or((body, ""));
        let (credentials, host_port) = match authority.rsplit_once('@') {
            Some((credentials, host)) => (Some(credentials), host),
            None => (None, authority),
        };
        let (host, port) = if let Some(ipv6) = host_port.strip_prefix('[') {
            let (host, suffix) = ipv6.split_once(']').ok_or_else(invalid)?;
            let port = if suffix.is_empty() { "" } else { suffix.strip_prefix(':').ok_or_else(invalid)? };
            (host, port)
        } else {
            host_port.rsplit_once(':').unwrap_or((host_port, ""))
        };
        if host.is_empty() || host.bytes().any(|c| c.is_ascii_whitespace()) {
            return Err(invalid());
        }
        let port = if port.is_empty() { 6379 } else { port.parse().map_err(|_| invalid())? };
        let database = match path.trim_matches('/') {
            "" => 0,
            db => db.parse().map_err(|_| "Invalid database number- InvalidClientConfig")?,
        };
        let decode = |part: &str| url_decode(&part.replace('+', "%2B"));
        let (username, password) = match credentials {
            Some(parts) => {
                let (user, pass) = parts.split_once(':').unwrap_or((parts, ""));
                ((!user.is_empty()).then(|| decode(user)), parts.contains(':').then(|| decode(pass)))
            }
            None => (None, None),
        };
        Ok(Self { host: host.into(), port, username, password, database })
    }

    fn open(&self) -> Result<BufReader<TcpStream>, String> {
        let timeout = Duration::from_secs(1);
        let addresses = (self.host.as_str(), self.port).to_socket_addrs().map_err(|e| e.to_string())?;
        let mut result = Err(io::Error::new(io::ErrorKind::AddrNotAvailable, "No Redis socket address"));
        for addr in addresses {
            result = TcpStream::connect_timeout(&addr, timeout);
            if result.is_ok() {
                break;
            }
        }
        let socket = result.map_err(|e| e.to_string())?;
        socket.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
        socket.set_write_timeout(Some(timeout)).map_err(|e| e.to_string())?;
        let mut connection = BufReader::new(socket);
        if let Some(pass) = &self.password {
            let args = match &self.username {
                Some(user) => vec!["AUTH", user, pass],
                None => vec!["AUTH", pass],
            };
            match redis_command(&mut connection, &args) {
                Ok(Resp::Text(value)) if value == "OK" => {}
                Err(e) => return Err(e),
                Ok(_) => return Err("Password authentication failed- AuthenticationFailed".into()),
            }
        }
        if self.database != 0 {
            redis_command(&mut connection, &["SELECT", &self.database.to_string()])?;
        }
        Ok(connection)
    }
}

impl RedisQueue {
    fn response(result: Result<Json, String>) -> String {
        match result {
            Ok(value) => json!({"success": true, "content": value}).to_string(),
            Err(error) => json!({"success": false, "content": error}).to_string(),
        }
    }

    fn connect(&mut self, url: &str) -> String {
        let result = RedisEndpoint::parse(url).and_then(|endpoint| {
            endpoint.open()?;
            self.queue = Some(endpoint);
            Ok(json!(""))
        });
        let address = if url.contains('@') { "Redis" } else { url };
        Self::response(result.map_err(|e| format!("Failed to connect to {address}: {e}")))
    }

    fn disconnect(&mut self) -> String {
        self.queue = None;
        Self::response(Ok(json!("")))
    }

    fn request(&self, args: &[&str], convert: impl FnOnce(Resp) -> Result<Json, String>) -> Result<Json, String> {
        let endpoint = self.queue.as_ref().ok_or("Not Connected")?;
        let mut connection = endpoint.open().map_err(|e| format!("Failed to get connection: {e}"))?;
        redis_command(&mut connection, args).and_then(convert)
            .map_err(|e| format!("Failed to perform {} operation: {e}", args[0]))
    }

    fn lpush(&self, key: &str, payload: &str) -> String {
        let value: Json = match serde_json::from_str(payload) {
            Ok(value) => value,
            Err(e) => return Self::response(Err(format!("Failed to deserialize JSON: {e}"))),
        };
        let items = match value {
            Json::Null if self.queue.is_none() => return Self::response(Err("Not Connected".into())),
            Json::Null => return Self::response(Err("Failed to perform LPUSH operation: Data sent was null".into())),
            Json::Array(items) => items,
            value => vec![value],
        };
        let encoded: Vec<_> = items.iter().map(Json::to_string).collect();
        let mut args = vec!["LPUSH", key];
        args.extend(encoded.iter().map(String::as_str));
        Self::response(self.request(&args, |reply| match reply {
            Resp::Int(length) => Ok(json!(length)),
            _ => Err("Expected a Redis integer response".into()),
        }))
    }

    fn lrange(&self, key: &str, from: &str, to: &str) -> String {
        let from = from.parse::<isize>().unwrap_or(0).to_string();
        let to = to.parse::<isize>().unwrap_or(-1).to_string();
        Self::response(self.request(&["LRANGE", key, &from, &to], Resp::into_strings))
    }

    fn lpop(&self, key: &str, count: &str) -> String {
        let count = count.parse::<usize>().unwrap_or(0);
        let result = if count == 0 {
            self.request(&["LPOP", key], |reply| reply.into_string().map(Json::String))
        } else {
            self.request(&["LPOP", key, &count.to_string()], Resp::into_strings)
        };
        Self::response(result)
    }
}

#[derive(Default)]
struct RedisPubSub {
    control: Option<mpsc::SyncSender<RedisAction>>,
    output: Option<mpsc::Receiver<(String, String)>>,
}

enum RedisAction {
    Subscribe(String),
    Publish(String, String),
}

impl RedisPubSub {
    fn connect(&mut self, address: &str) -> String {
        let start = || -> Result<Self, String> {
            let endpoint = RedisEndpoint::parse(address)?;
            let subscriber = endpoint.open()?;
            let publisher = endpoint.open()?;
            let (control, requests) = mpsc::sync_channel(1000);
            let (messages, output) = mpsc::sync_channel(1000);
            std::thread::Builder::new().spawn(move || {
                if let Err(error) = Self::run(subscriber, publisher, requests, &messages) {
                    let _ = messages.send(("RUSTG_REDIS_ERROR_CHANNEL".into(), error));
                }
            }).map_err(|error| error.to_string())?;
            Ok(Self { control: Some(control), output: Some(output) })
        };
        match start() {
            Ok(connection) => {
                *self = connection;
                String::new()
            }
            Err(error) => error,
        }
    }

    fn send(&self, action: RedisAction) -> String {
        let Some(control) = &self.control else { return "Not connected".into() };
        control.try_send(action).err().map_or_else(String::new, |error| error.to_string())
    }

    fn messages(&self) -> String {
        let mut messages: HashMap<String, Vec<String>> = HashMap::default();
        if let Some(output) = &self.output {
            for (channel, message) in output.try_iter() {
                messages.entry(channel).or_default().push(message);
            }
        }
        serde_json::to_string(&messages).expect("Redis message map serializes as JSON")
    }

    fn run(
        mut subscriber: BufReader<TcpStream>,
        mut publisher: BufReader<TcpStream>,
        requests: mpsc::Receiver<RedisAction>,
        messages: &mpsc::SyncSender<(String, String)>,
    ) -> Result<(), String> {
        let idle = Duration::from_millis(50);
        let deadline = Duration::from_secs(1);
        loop {
            match requests.try_recv() {
                Ok(RedisAction::Subscribe(channel)) => {
                    // Wait for confirmation before any subsequent PUBLISH on
                    // the other connection. Deliver messages interleaved with it.
                    write_resp_command(subscriber.get_mut(), &["SUBSCRIBE", &channel])
                        .map_err(|error| error.to_string())?;
                    loop {
                        let reply = read_resp(&mut subscriber).map_err(|error| error.to_string())?;
                        if Self::receive(reply, messages)? { break; }
                    }
                }
                Ok(RedisAction::Publish(channel, message)) => {
                    redis_command(&mut publisher, &["PUBLISH", &channel, &message])?;
                }
                Err(TryRecvError::Disconnected) => return Ok(()),
                Err(TryRecvError::Empty) => {
                    // Only time out while waiting for the start of a frame.
                    // Once reading it, a timeout must terminate the connection.
                    subscriber.get_ref().set_read_timeout(Some(idle)).map_err(|error| error.to_string())?;
                    let ready = subscriber.fill_buf().map(|buffer| !buffer.is_empty());
                    subscriber.get_ref().set_read_timeout(Some(deadline)).map_err(|error| error.to_string())?;
                    match ready {
                        Ok(false) => return Err("Redis subscription connection closed".into()),
                        Ok(true) => {}
                        Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => continue,
                        Err(error) => return Err(error.to_string()),
                    }
                    let reply = read_resp(&mut subscriber).map_err(|error| error.to_string())?;
                    Self::receive(reply, messages)?;
                }
            }
        }
    }

    fn receive(reply: Resp, messages: &mpsc::SyncSender<(String, String)>) -> Result<bool, String> {
        let elements = match reply {
            Resp::Error(error) => return Err(error),
            Resp::Array(elements) => elements,
            _ => return Err("Invalid Redis Pub/Sub response".into()),
        };
        let mut elements = elements.into_iter();
        match (elements.next(), elements.next(), elements.next(), elements.next()) {
            (Some(Resp::Text(kind)), Some(Resp::Text(channel)), Some(Resp::Text(message)), None)
                if kind == "message" =>
            {
                if let Err(TrySendError::Disconnected(_)) = messages.try_send((channel, message)) {
                    return Err("Redis Pub/Sub receiver disconnected".into());
                }
                Ok(false)
            }
            (Some(Resp::Text(kind)), Some(Resp::Text(_)), Some(Resp::Int(_)), None)
                if kind == "subscribe" => Ok(true),
            _ => Err("Invalid Redis Pub/Sub response".into()),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Resp {
    Nil,
    Int(i64),
    Text(String),
    Array(Vec<Resp>),
    Error(String),
}

impl Resp {
    fn into_string(self) -> Result<String, String> {
        match self {
            Self::Text(text) => Ok(text),
            Self::Int(int) => Ok(int.to_string()),
            Self::Nil => Err(concat!(
                "Response was of incompatible type - TypeError: ",
                "\"Response type not string compatible.\" (response was nil)"
            ).into()),
            _ => Err("Expected a Redis string response".into()),
        }
    }

    fn into_strings(self) -> Result<Json, String> {
        match self {
            Self::Nil => Ok(json!([])),
            Self::Array(items) => items.into_iter().map(Self::into_string)
                .collect::<Result<Vec<_>, _>>().map(|items| json!(items)),
            _ => Err("Expected a Redis array response".into()),
        }
    }
}

fn write_resp_command(writer: &mut impl Write, args: &[&str]) -> io::Result<()> {
    let mut command = Vec::new();
    write!(command, "*{}\r\n", args.len())?;
    for arg in args {
        write!(command, "${}\r\n", arg.len())?;
        command.extend_from_slice(arg.as_bytes());
        command.extend_from_slice(b"\r\n");
    }
    writer.write_all(&command)
}

const REDIS_MAX_REPLY: u64 = 64 * 1024 * 1024;

fn read_resp(reader: &mut impl BufRead) -> io::Result<Resp> {
    // Limit the whole reply, including arrays of individually small values.
    read_resp_value(&mut reader.take(REDIS_MAX_REPLY), 0)
}

fn read_resp_value(reader: &mut impl BufRead, depth: usize) -> io::Result<Resp> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid Redis response");
    if depth >= 32 {
        return Err(invalid());
    }
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let header = line.as_bytes();
    if header.len() < 3 || !header.ends_with(b"\r\n") {
        return Err(invalid());
    }
    let body = std::str::from_utf8(&header[1..header.len() - 2]).map_err(|_| invalid())?;
    match header[0] {
        b'+' => Ok(Resp::Text(body.into())),
        b'-' => Ok(Resp::Error(body.into())),
        b':' => body.parse().map(Resp::Int).map_err(|_| invalid()),
        kind @ (b'$' | b'*') => {
            if body == "-1" {
                return Ok(Resp::Nil);
            }
            let length: usize = body.parse().map_err(|_| invalid())?;
            if kind == b'*' {
                let mut items = Vec::new();
                for _ in 0..length {
                    items.push(read_resp_value(reader, depth + 1)?);
                }
                return Ok(Resp::Array(items));
            }
            if length as u64 >= REDIS_MAX_REPLY {
                return Err(invalid());
            }
            let mut text = Vec::new();
            (&mut *reader).take(length as u64).read_to_end(&mut text)?;
            let mut terminator = [0; 2];
            reader.read_exact(&mut terminator)?;
            if text.len() != length || terminator != *b"\r\n" {
                return Err(invalid());
            }
            String::from_utf8(text).map(Resp::Text).map_err(|_| invalid())
        }
        _ => Err(invalid()),
    }
}

fn redis_command(connection: &mut BufReader<TcpStream>, args: &[&str]) -> Result<Resp, String> {
    write_resp_command(connection.get_mut(), args).map_err(|e| e.to_string())?;
    match read_resp(connection).map_err(|e| e.to_string())? {
        Resp::Error(error) => {
            let (code, message) = error.split_once(' ').unwrap_or((&error, ""));
            match code {
                "ERR" => Err(format!("An error was signalled by the server - ResponseError: {message}")),
                _ => Err(format!("{code}: {message}")),
            }
        }
        reply => Ok(reply),
    }
}

fn hmac<D: Digest, const BLOCK: usize>(key: &[u8], data: &[u8]) -> impl AsRef<[u8]> {
    // RFC 2104. All supported seeds fit inside the compression block.
    let mut inner = [0x36; BLOCK];
    let mut outer = [0x5c; BLOCK];
    for (i, byte) in key.iter().enumerate() {
        inner[i] ^= byte;
        outer[i] ^= byte;
    }
    let intermediate = D::new().chain_update(inner).chain_update(data).finalize();
    D::new().chain_update(outer).chain_update(intermediate).finalize()
}

struct TotpKey<'a> {
    algorithm: &'a str,
    seed: Vec<u8>,
}

impl<'a> TotpKey<'a> {
    fn parse(algorithm: &'a str, seed: &str) -> Result<Self, &'static str> {
        let seed = decode_base32(&seed.trim_end_matches('=').to_ascii_uppercase(), false)
            .filter(|bytes| (10..=64).contains(&bytes.len()))
            .ok_or("ERROR: BadSeed")?;
        if !matches!(algorithm, "sha1" | "sha256" | "sha512") {
            return Err("ERROR: InvalidAlgorithm");
        }
        Ok(Self { algorithm, seed })
    }

    fn code(&self, step: u64, digits: u32) -> String {
        let step = step.to_be_bytes();
        let digest = match self.algorithm {
            "sha1" => hmac::<sha1::Sha1, 64>(&self.seed, &step).as_ref().to_vec(),
            "sha256" => hmac::<Sha256, 64>(&self.seed, &step).as_ref().to_vec(),
            "sha512" => hmac::<Sha512, 128>(&self.seed, &step).as_ref().to_vec(),
            _ => unreachable!(),
        };
        let offset = usize::from(digest[digest.len() - 1] & 0xf);
        let number = u32::from_be_bytes(digest[offset..offset + 4].try_into().unwrap()) & 0x7fffffff;
        let base = 10u32.pow(digits);
        (base + number % base).to_string()[1..].to_owned()
    }
}

fn totp_tolerance(value: &str) -> Result<i32, &'static str> {
    value.parse::<i32>().map_err(|_| "ERROR: Tolerance not a valid integer")
}

fn totp(algorithm: &str, seed: &str, tolerance: Option<&str>, seconds: u64) -> String {
    let step = seconds / 30;
    let tolerance = match tolerance.map(totp_tolerance).transpose() {
        Ok(tolerance) => tolerance,
        Err(e) => return e.into(),
    };
    if tolerance.is_some_and(|value| value < 0) {
        return "[]".into();
    }
    let key = match TotpKey::parse(algorithm, seed) {
        Ok(key) => key,
        Err(e) => return e.into(),
    };
    match tolerance {
        None => key.code(step, 6),
        Some(tolerance) => {
            let codes: Vec<_> = (-tolerance..=tolerance)
                .map(|offset| key.code(step.saturating_add_signed(offset.into()), 6))
                .collect();
            json!(codes).to_string()
        }
    }
}

// The stock exports generate codes and tolerance windows. This convenience
// export uses the same seed, algorithm, step, digit count and window.
fn totp_verify(algorithm: &str, seed: &str, code: &str, tolerance: &str, seconds: u64) -> String {
    let tolerance = if tolerance.is_empty() { "0" } else { tolerance };
    let tolerance = match totp_tolerance(tolerance) {
        Ok(value) => value,
        Err(e) => return e.into(),
    };
    let key = match TotpKey::parse(algorithm, seed) {
        Ok(key) => key,
        Err(e) => return e.into(),
    };
    if tolerance < 0 || code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return "false".into();
    }
    let mut valid = false;
    for offset in -tolerance..=tolerance {
        let expected = key.code((seconds / 30).saturating_add_signed(offset.into()), 6);
        let diff = expected.bytes().zip(code.bytes()).fold(0, |diff, (a, b)| diff | (a ^ b));
        valid |= diff == 0;
    }
    valid.to_string()
}

fn cuid2(length: u16) -> String {
    if length < 2 {
        return String::new();
    }
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    static FINGERPRINT: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    let fingerprint = FINGERPRINT.get_or_init(rand::random);
    let mut rng = rand::rng();
    let salt: [u8; 32] = rng.random();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let counter = COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
    let mut hash: [u8; 64] = Sha512::new()
        .chain_update(now.as_millis().to_be_bytes())
        .chain_update(salt)
        .chain_update(counter.to_be_bytes())
        .chain_update(fingerprint)
        .finalize().into();
    // Convert the unsigned digest to base 36 using long division.
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut digits = Vec::new();
    let mut first = 0;
    while first < hash.len() {
        let mut remainder = 0;
        for byte in &mut hash[first..] {
            let number = (remainder << 8) | u16::from(*byte);
            *byte = (number / 36) as u8;
            remainder = number % 36;
        }
        digits.push(ALPHABET[remainder as usize] as char);
        first += hash[first..].iter().take_while(|&&b| b == 0).count();
    }
    let letter = char::from(rng.random_range(b'a'..=b'z'));
    std::iter::once(letter).chain(digits.into_iter().rev())
        .take(usize::from(length)).collect()
}

// ISO/IEC 18004 Model 2, medium error correction, versions 1 through 40.
const QR_ECC_PER_BLOCK: [usize; 40] = [
    10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26,
    26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
];
const QR_ECC_BLOCKS: [usize; 40] = [
    1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16,
    17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49,
];
const QR_ALPHANUMERIC: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
const QR_QUIET_ZONE: usize = 4;
const QR_MODULE_SIZE: usize = 8;
const QR_TOO_LONG: &str = "Error: Could not read data into QR code: data too long";

#[derive(Clone, Copy)]
enum QrMode {
    Numeric,
    Alphanumeric,
    Byte,
}

impl QrMode {
    fn count_bits(self, group: usize) -> usize {
        match self {
            Self::Numeric => [10, 12, 14][group],
            Self::Alphanumeric => [9, 11, 13][group],
            Self::Byte => [8, 16, 16][group],
        }
    }

    fn data_bits(self, count: usize) -> usize {
        match self {
            Self::Numeric => (10 * count).div_ceil(3),
            Self::Alphanumeric => (11 * count).div_ceil(2),
            Self::Byte => 8 * count,
        }
    }

    fn encode(self, group: usize, input: &[u8], bits: &mut Vec<bool>) {
        let indicator = match self {
            Self::Numeric => 1,
            Self::Alphanumeric => 2,
            Self::Byte => 4,
        };
        qr_push_bits(bits, indicator, 4);
        qr_push_bits(bits, input.len(), self.count_bits(group));
        match self {
            Self::Numeric => {
                for chunk in input.chunks(3) {
                    let value = chunk.iter().fold(0, |n, &digit| n * 10 + usize::from(digit - b'0'));
                    qr_push_bits(bits, value, self.data_bits(chunk.len()));
                }
            }
            Self::Alphanumeric => {
                for chunk in input.chunks(2) {
                    let value = chunk.iter().fold(0, |n, digit| {
                        n * 45 + QR_ALPHANUMERIC.iter().position(|b| b == digit).unwrap()
                    });
                    qr_push_bits(bits, value, self.data_bits(chunk.len()));
                }
            }
            Self::Byte => bits.extend(input.iter().flat_map(|value| {
                (0..8).rev().map(move |bit| value >> bit & 1 != 0)
            })),
        }
    }
}

fn qr_push_bits(bits: &mut Vec<bool>, value: usize, count: usize) {
    bits.extend((0..count).rev().map(|shift| (value >> shift) & 1 != 0));
}

fn qr_segments(input: &[u8], group: usize) -> Vec<bool> {
    // Find the cheapest sequence of numeric, alphanumeric and UTF-8 byte segments.
    let mut best = vec![(usize::MAX, 0, QrMode::Byte); input.len() + 1];
    best[0].0 = 0;
    for start in 0..input.len() {
        let start_cost = best[start].0;
        for mode in [QrMode::Numeric, QrMode::Alphanumeric, QrMode::Byte] {
            let count_bits = mode.count_bits(group);
            let max = (1 << count_bits) - 1;
            for (offset, byte) in input[start..].iter().take(max).enumerate() {
                let encodable = match mode {
                    QrMode::Numeric => byte.is_ascii_digit(),
                    QrMode::Alphanumeric => QR_ALPHANUMERIC.contains(byte),
                    QrMode::Byte => true,
                };
                if !encodable {
                    break;
                }
                let count = offset + 1;
                let end = start + count;
                let cost = start_cost + 4 + count_bits + mode.data_bits(count);
                if cost < best[end].0 {
                    best[end] = (cost, start, mode);
                }
            }
        }
    }
    let mut segments = Vec::new();
    let mut end = input.len();
    let mut bits = Vec::with_capacity(best[end].0);
    while end != 0 {
        let (_, start, mode) = best[end];
        segments.push((mode, &input[start..end]));
        end = start;
    }
    for (mode, data) in segments.into_iter().rev() {
        mode.encode(group, data, &mut bits);
    }
    bits
}

fn qr_total_codewords(version: usize) -> usize {
    // Start with the available area after mandatory finder and timing patterns.
    let mut modules = (16 * version + 128) * version + 64;
    if version >= 2 {
        let centers = version / 7 + 2;
        modules -= (25 * centers - 10) * centers - 55;
    }
    if version >= 7 {
        modules -= 36; // Two copies of the version bits.
    }
    modules / 8
}

fn qr_multiply(mut a: u8, mut b: u8) -> u8 {
    // GF(256) with the QR generator polynomial x^8 + x^4 + x^3 + x^2 + 1.
    let mut product = 0;
    while b != 0 {
        if b & 1 != 0 {
            product ^= a;
        }
        a = (a << 1) ^ if a & 0x80 != 0 { 0x1d } else { 0 };
        b >>= 1;
    }
    product
}

fn qr_interleave(data: &[u8], total: usize, blocks: usize, ecc: usize) -> Vec<u8> {
    let mut polynomial = vec![1];
    let mut root = 1;
    for _ in 0..ecc {
        polynomial.push(0);
        for i in (1..polynomial.len()).rev() {
            polynomial[i] ^= qr_multiply(polynomial[i - 1], root);
        }
        root = qr_multiply(root, 2);
    }

    let mut codewords = Vec::with_capacity(blocks);
    let short_blocks = blocks - total % blocks;
    let mut start = 0;
    for block in 0..blocks {
        let count = data.len() / blocks + usize::from(block >= short_blocks);
        let bytes = &data[start..start + count];
        start += count;
        let mut remainder = vec![0; ecc];
        for &byte in bytes {
            let factor = remainder[0] ^ byte;
            remainder.rotate_left(1);
            remainder[ecc - 1] = 0;
            for (rem, coefficient) in remainder.iter_mut().zip(&polynomial[1..]) {
                *rem ^= qr_multiply(*coefficient, factor);
            }
        }
        codewords.push((bytes, remainder));
    }
    let mut result = Vec::with_capacity(total);
    for i in 0..=data.len() / blocks {
        result.extend(codewords.iter().filter_map(|(bytes, _)| bytes.get(i).copied()));
    }
    for i in 0..ecc {
        result.extend(codewords.iter().map(|(_, bytes)| bytes[i]));
    }
    result
}

struct QrMatrix {
    size: usize,
    pixels: Vec<bool>,
    reserved: Vec<bool>,
}

impl QrMatrix {
    fn encode(input: &[u8]) -> Option<Self> {
        if input.len() > 5596 {
            return None;
        }
        for (group, versions) in [1..=9, 10..=26, 27..=40].into_iter().enumerate() {
            let mut bits = qr_segments(input, group);
            for version in versions {
                let total = qr_total_codewords(version);
                let blocks = QR_ECC_BLOCKS[version - 1];
                let ecc = QR_ECC_PER_BLOCK[version - 1];
                let capacity = total - blocks * ecc;
                if bits.len() > capacity * 8 {
                    continue;
                }
                let terminated = (bits.len() + 4).min(capacity * 8).div_ceil(8) * 8;
                bits.resize(terminated, false);
                let mut data: Vec<u8> = bits.chunks_exact(8).map(|bits| {
                    bits.iter().fold(0, |byte, &bit| (byte << 1) | u8::from(bit))
                }).collect();
                data.extend([0xec, 0x11].into_iter().cycle().take(capacity - data.len()));
                return Some(Self::layout(version, &qr_interleave(&data, total, blocks, ecc)));
            }
        }
        None
    }

    fn set_function(&mut self, x: usize, y: usize, dark: bool) {
        let i = y * self.size + x;
        self.pixels[i] = dark;
        self.reserved[i] = true;
    }

    fn draw_square(&mut self, x: usize, y: usize, radius: usize, light: impl Fn(usize) -> bool) {
        for py in y.saturating_sub(radius)..=(y + radius).min(self.size - 1) {
            for px in x.saturating_sub(radius)..=(x + radius).min(self.size - 1) {
                self.set_function(px, py, !light(px.abs_diff(x).max(py.abs_diff(y))));
            }
        }
    }

    fn draw_format(&mut self, mask: usize) {
        // M has format bits 00. The remaining three data bits encode the mask.
        let bits = qr_bch(mask, 10, 0x537) ^ 0x5412;
        for i in 0..15 {
            let dark = bits >> i & 1 != 0;
            let (x, y) = match i {
                0..=5 => (8, i),
                6..=7 => (8, i + 1),
                8 => (7, 8),
                _ => (14 - i, 8),
            };
            self.set_function(x, y, dark);
            if i < 8 {
                self.set_function(self.size - 1 - i, 8, dark);
            } else {
                self.set_function(8, self.size - 15 + i, dark);
            }
        }
        self.set_function(8, self.size - 8, true);
    }

    fn layout(version: usize, codewords: &[u8]) -> Self {
        let size = version * 4 + 17;
        let mut matrix = Self { size, pixels: vec![false; size * size], reserved: vec![false; size * size] };
        for i in 0..size {
            matrix.set_function(6, i, i % 2 == 0);
            matrix.set_function(i, 6, i % 2 == 0);
        }
        for (x, y) in [(3, 3), (size - 4, 3), (3, size - 4)] {
            matrix.draw_square(x, y, 4, |distance| matches!(distance, 2 | 4));
        }
        if version >= 2 {
            let count = version / 7 + 2;
            let step = (version * 8 + count * 3 + 5) / (count * 4 - 4) * 2;
            let centers: Vec<_> = std::iter::once(6)
                .chain((0..count - 1).rev().map(|i| size - 7 - step * i)).collect();
            for &x in &centers {
                for &y in &centers {
                    let last = size - 7;
                    if (x, y) != (6, 6) && (x, y) != (6, last) && (x, y) != (last, 6) {
                        matrix.draw_square(x, y, 2, |distance| distance == 1);
                    }
                }
            }
        }
        if version >= 7 {
            let bits = qr_bch(version, 12, 0x1f25);
            for i in 0..18 {
                let (x, y) = (size - 11 + i % 3, i / 3);
                let dark = bits >> i & 1 != 0;
                matrix.set_function(x, y, dark);
                matrix.set_function(y, x, dark);
            }
        }
        matrix.draw_format(0);
        let mut right = size - 1;
        let mut bits = codewords.iter().flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1 != 0));
        let mut upward = true;
        while right > 0 {
            if right == 6 {
                right = 5;
            }
            for row in 0..size {
                let y = if upward { size - 1 - row } else { row };
                for x in [right, right - 1] {
                    let i = y * size + x;
                    if !matrix.reserved[i] {
                        matrix.pixels[i] = bits.next().unwrap_or(false);
                    }
                }
            }
            upward = !upward;
            right = right.saturating_sub(2);
        }
        debug_assert!(bits.next().is_none());

        let unmasked = matrix.pixels.clone();
        let mut best_score = usize::MAX;
        let mut best = Vec::new();
        for mask in 0..8 {
            matrix.pixels.copy_from_slice(&unmasked);
            matrix.draw_format(mask);
            for (i, pixel) in matrix.pixels.iter_mut().enumerate() {
                if !matrix.reserved[i] && qr_mask(mask, i % size, i / size) {
                    *pixel = !*pixel;
                }
            }
            let score = matrix.penalty();
            if score < best_score {
                best_score = score;
                best.clone_from(&matrix.pixels);
            }
        }
        matrix.pixels = best;
        matrix
    }

    fn penalty(&self) -> usize {
        let size = self.size;
        let dark = self.pixels.iter().filter(|&&pixel| pixel).count();
        let mut score = (200 * dark / self.pixels.len()).abs_diff(100);
        let mut column = vec![false; size];
        for i in 0..size {
            for (j, cell) in column.iter_mut().enumerate() {
                *cell = self.pixels[j * size + i];
            }
            let row = &self.pixels[i * size..][..size];
            for line in [row, &column] {
                score += line.chunk_by(|a, b| a == b).map(|run| {
                    if run.len() >= 5 { run.len() - 2 } else { 0 }
                }).sum::<usize>();
                for (start, window) in line.windows(7).enumerate() {
                    if window == [true, false, true, true, true, false, true] {
                        let before = &line[start.saturating_sub(4)..start];
                        let after = &line[start + 7..(start + 11).min(size)];
                        if before.iter().all(|&cell| !cell) || after.iter().all(|&cell| !cell) {
                            score += 40;
                        }
                    }
                }
            }
            if i > 0 {
                let previous = &self.pixels[(i - 1) * size..][..size];
                score += 3 * (1..size).filter(|&x| {
                    row[x] == row[x - 1] && row[x] == previous[x] && row[x] == previous[x - 1]
                }).count();
            }
        }
        score
    }

    fn pixel_width(&self) -> usize {
        (self.size + 2 * QR_QUIET_ZONE) * QR_MODULE_SIZE
    }

    fn dark_modules(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.pixels.iter().enumerate().filter(|(_, pixel)| **pixel).map(|(i, _)| {
            let x = (i % self.size + QR_QUIET_ZONE) * QR_MODULE_SIZE;
            let y = (i / self.size + QR_QUIET_ZONE) * QR_MODULE_SIZE;
            (x, y)
        })
    }
}

fn qr_bch(value: usize, shift: usize, divisor: usize) -> usize {
    let mut remainder = value;
    for _ in 0..shift {
        remainder <<= 1;
        if remainder >> shift & 1 != 0 {
            remainder ^= divisor;
        }
    }
    (value << shift) | remainder
}

fn qr_mask(mask: usize, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (x / 3 + y / 2) % 2 == 0,
        5 => x * y % 2 + x * y % 3 == 0,
        6 => (x * y % 2 + x * y % 3) % 2 == 0,
        7 => ((x + y) % 2 + x * y % 3) % 2 == 0,
        _ => unreachable!(),
    }
}

fn qr_svg(data: &str) -> String {
    use std::fmt::Write;
    let Some(code) = QrMatrix::encode(data.as_bytes()) else {
        return QR_TOO_LONG.into();
    };
    let w = code.pixel_width();
    let mut svg = format!(concat!(
        r#"<?xml version="1.0" standalone="yes"?>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg" version="1.1" width="{w}" height="{w}""#,
        r#" viewBox="0 0 {w} {w}" shape-rendering="crispEdges">"#,
        r##"<rect x="0" y="0" width="{w}" height="{w}" fill="#fff"/>"##,
        r##"<path fill="#000" d=""##,
    ), w = w);
    let unit = QR_MODULE_SIZE;
    for (x, y) in code.dark_modules() {
        write!(svg, "M{x} {y}h{unit}v{unit}H{x}V{y}").unwrap();
    }
    svg.push_str(r#""/></svg>"#);
    svg
}

fn qr_png(path: &str, data: &str) -> String {
    let Some(code) = QrMatrix::encode(data.as_bytes()) else {
        return QR_TOO_LONG.into();
    };
    let width = code.pixel_width();
    let white = lodepng::RGBA::new(255, 255, 255, 255);
    let black = lodepng::RGBA::new(0, 0, 0, 255);
    let mut pixels = vec![white; width * width];
    for (x, y) in code.dark_modules() {
        for row in y..y + QR_MODULE_SIZE {
            pixels[row * width + x..][..QR_MODULE_SIZE].fill(black);
        }
    }
    match lodepng::encode32_file(path, &pixels, width, width) {
        Ok(()) => path.to_owned(),
        Err(e) => format!("Error: Could not write QR code image to path: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn world(root: &std::path::Path) -> Vm {
        let dme = root.join("world.dme");
        std::fs::write(&dme, "/world\n    maxx = 1\n    maxy = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        Vm::new(ctx, tree, root.to_owned(), Default::default())
    }

    fn call(vm: &mut Vm, name: &str, args: &[&str]) -> String {
        let args = args.iter().map(|arg| Value::str(arg)).collect::<Vec<_>>();
        let result = vm.call_ext("librust_g.so", name, &args, Value::Null).unwrap();
        vm.flat(&result).to_string()
    }

    fn await_job(vm: &mut Vm, id: &str) -> String {
        let limit = Instant::now() + Duration::from_secs(10);
        loop {
            let result = call(vm, "iconforge_check", &[id]);
            if result != "NO RESULTS YET" {
                return result;
            }
            assert!(Instant::now() < limit, "job {id} did not finish");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn rustg_json_depth_counts_containers_after_duplicate_keys_resolve() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        let mut valid = |text: &str| call(&mut vm, "json_is_valid", &[text]);
        let seven = "[[[[[[[0]]]]]]]";
        assert_eq!(valid(seven), "true");
        assert_eq!(valid(&format!("[{seven}]")), "false");
        assert_eq!(valid(r#"{"deep":[[[[[["end"]]]]]]}"#), "true");
        assert_eq!(valid(r#"{"deep":[[[[[[{}]]]]]]}"#), "false");
        assert_eq!(valid(&format!(r#"{{"a":{seven},"a":1}}"#)), "true");
        assert_eq!(valid(&format!(r#"{{"a":1,"a":{seven}}}"#)), "false");
        assert_eq!(valid(r#"{"text":"[[[[[[[["}"#), "true");
        assert_eq!(valid(r#"{"broken":[1,]}"#), "false");
        assert_eq!(valid(&format!("[{}0]", "0,".repeat(16_383))), "true");
    }

    #[test]
    fn dice_export_rolls_and_checks_basic_expressions() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        assert_eq!(call(&mut vm, "roll_dice", &["2d1 + 12 - d1"]), "13");
        for _ in 0..20 {
            let roll = call(&mut vm, "roll_dice", &["2d6-1"]).parse::<i32>().unwrap();
            assert!((1..=11).contains(&roll));
        }
        assert_eq!(call(&mut vm, "roll_dice", &["d0"]), "Invalid dice expression");
        assert_eq!(call(&mut vm, "roll_dice", &["100001d6"]), "Too many dice");
        assert_eq!(call(&mut vm, "roll_dice", &["2d6+"]), "Invalid dice expression");
    }

    #[test]
    fn file_and_log_exports_match_upstream_formats() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        let path = root.path().join("rustg.txt");
        let path = path.to_str().unwrap();
        assert_eq!(call(&mut vm, "file_write", &["old", path]), "");
        #[cfg(unix)]
        let old_inode = std::fs::File::open(path).unwrap();
        assert_eq!(call(&mut vm, "file_write", &["first\r\n", path]), "");
        assert_eq!(call(&mut vm, "file_append", &["second", path]), "");
        assert_eq!(call(&mut vm, "file_read", &[path]), "first\nsecond");
        assert_eq!(call(&mut vm, "file_get_line_count", &[path]), "2");
        #[cfg(unix)]
        {
            let mut text = String::new();
            (&old_inode).read_to_string(&mut text).unwrap();
            assert_eq!(text, "old");
        }
        assert_eq!(call(&mut vm, "log_write", &[path, " raw", "false"]), "");
        assert_eq!(call(&mut vm, "log_write", &[path, " log\ncontinuation"]), "");
        assert_eq!(call(&mut vm, "log_close_all", &[]), "");
        let contents = std::fs::read_to_string(path).unwrap();
        assert!(contents.starts_with("first\r\nsecond raw["));
        assert!(contents.ends_with("]  log\n - continuation\n"));
    }

    #[test]
    fn async_rustg_file_append_and_write_preserve_order_and_coherence() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        let path = root.path().join("nested/burst.log");
        let path_str = path.to_str().unwrap();
        assert_eq!(call(&mut vm, "file_write", &["header\n", path_str]), "");
        for i in 0..100 {
            assert_eq!(call(&mut vm, "file_append", &[&format!("line-{i}\n"), path_str]), "");
        }
        assert_eq!(call(&mut vm, "file_exists", &[path_str]), "true");
        assert_eq!(call(&mut vm, "file_get_line_count", &[path_str]), "101");
        let read_back = call(&mut vm, "file_read", &[path_str]);
        assert!(read_back.starts_with("header\nline-0\n"));
        assert!(read_back.ends_with("line-99\n"));
        // Overwriting after buffered appends replaces cleanly without stale tail.
        assert_eq!(call(&mut vm, "file_write", &["reset\n", path_str]), "");
        assert_eq!(call(&mut vm, "file_append", &["tail\n", path_str]), "");
        vm.flush_savefiles(true).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "reset\ntail\n");
    }

    #[test]
    fn redis_pubsub_exports_deliver_and_drain_messages() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = format!("redis://{}", listener.local_addr().unwrap());
        let mock = std::thread::spawn(move || {
            let accept = || {
                let (socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                BufReader::new(socket)
            };
            let mut subscriber = accept();
            let mut publisher = accept();
            let text = |s: &str| Resp::Text(s.into());
            assert_eq!(
                read_resp(&mut subscriber).unwrap(),
                Resp::Array(vec![text("SUBSCRIBE"), text("example")])
            );
            subscriber.get_mut().write_all(b"*3\r\n$9\r\nsubscribe\r\n$7\r\nexample\r\n:1\r\n").unwrap();
            assert_eq!(
                read_resp(&mut publisher).unwrap(),
                Resp::Array(vec![text("PUBLISH"), text("example"), text("hello")])
            );
            publisher.get_mut().write_all(b":1\r\n").unwrap();
            subscriber.get_mut().write_all(b"*3\r\n$7\r\nmessage\r\n$7\r\nexample\r\n$5\r\nhello\r\n").unwrap();
            let mut eof = [0];
            assert_eq!(subscriber.read(&mut eof).unwrap(), 0);
        });
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        assert_eq!(call(&mut vm, "redis_publish", &["example", "hello"]), "Not connected");
        assert_eq!(call(&mut vm, "redis_connect", &[&address]), "");
        assert_eq!(call(&mut vm, "redis_subscribe", &["example"]), "");
        assert_eq!(call(&mut vm, "redis_publish", &["example", "hello"]), "");
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let messages = call(&mut vm, "redis_get_messages", &[]);
            if messages != "{}" {
                assert_eq!(messages, r#"{"example":["hello"]}"#);
                break;
            }
            assert!(Instant::now() < deadline, "Redis Pub/Sub message not delivered");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(call(&mut vm, "redis_get_messages", &[]), "{}");
        assert_eq!(call(&mut vm, "redis_disconnect", &[]), "");
        assert_eq!(call(&mut vm, "redis_subscribe", &["example"]), "Not connected");
        mock.join().unwrap();
    }

    #[test]
    fn ed25519_matches_rfc8032_section_7_1() {
        fn hex(input: &str) -> Vec<u8> {
            input
                .as_bytes()
                .chunks_exact(2)
                .map(|byte| u8::from_str_radix(std::str::from_utf8(byte).unwrap(), 16).unwrap())
                .collect()
        }

        // https://www.rfc-editor.org/rfc/rfc8032.html#section-7.1
        for (seed, public_key, message, signature) in [
            (
                "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
                "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
                "",
                concat!(
                    "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155",
                    "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
                ),
            ),
            (
                "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
                "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
                "72",
                concat!(
                    "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da",
                    "085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
                ),
            ),
            (
                "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
                "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
                "af82",
                concat!(
                    "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac",
                    "18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
                ),
            ),
            (
                "f5e5767cf153319517630f226876b86c8160cc583bc013744c6bf255f5cc0ee5",
                "278117fc144c72340f67d0f2316e8386ceffbf2b2428c9c51fef7c597f1d426e",
                concat!(
                    "08b8b2b733424243760fe426a4b54908632110a66c2f6591eabd3345e3e4eb98",
                    "fa6e264bf09efe12ee50f8f54e9f77b1e355f6c50544e23fb1433ddf73be84d8",
                    "79de7c0046dc4996d9e773f4bc9efe5738829adb26c81b37c93a1b270b20329d",
                    "658675fc6ea534e0810a4432826bf58c941efb65d57a338bbd2e26640f89ffbc",
                    "1a858efcb8550ee3a5e1998bd177e93a7363c344fe6b199ee5d02e82d522c4fe",
                    "ba15452f80288a821a579116ec6dad2b3b310da903401aa62100ab5d1a36553e",
                    "06203b33890cc9b832f79ef80560ccb9a39ce767967ed628c6ad573cb116dbef",
                    "efd75499da96bd68a8a97b928a8bbc103b6621fcde2beca1231d206be6cd9ec7",
                    "aff6f6c94fcd7204ed3455c68c83f4a41da4af2b74ef5c53f1d8ac70bdcb7ed1",
                    "85ce81bd84359d44254d95629e9855a94a7c1958d1f8ada5d0532ed8a5aa3fb2",
                    "d17ba70eb6248e594e1a2297acbbb39d502f1a8c6eb6f1ce22b3de1a1f40cc24",
                    "554119a831a9aad6079cad88425de6bde1a9187ebb6092cf67bf2b13fd65f270",
                    "88d78b7e883c8759d2c4f5c65adb7553878ad575f9fad878e80a0c9ba63bcbcc",
                    "2732e69485bbc9c90bfbd62481d9089beccf80cfe2df16a2cf65bd92dd597b07",
                    "07e0917af48bbb75fed413d238f5555a7a569d80c3414a8d0859dc65a46128ba",
                    "b27af87a71314f318c782b23ebfe808b82b0ce26401d2e22f04d83d1255dc51a",
                    "ddd3b75a2b1ae0784504df543af8969be3ea7082ff7fc9888c144da2af58429e",
                    "c96031dbcad3dad9af0dcbaaaf268cb8fcffead94f3c7ca495e056a9b47acdb7",
                    "51fb73e666c6c655ade8297297d07ad1ba5e43f1bca32301651339e22904cc8c",
                    "42f58c30c04aafdb038dda0847dd988dcda6f3bfd15c4b4c4525004aa06eeff8",
                    "ca61783aacec57fb3d1f92b0fe2fd1a85f6724517b65e614ad6808d6f6ee34df",
                    "f7310fdc82aebfd904b01e1dc54b2927094b2db68d6f903b68401adebf5a7e08",
                    "d78ff4ef5d63653a65040cf9bfd4aca7984a74d37145986780fc0b16ac451649",
                    "de6188a7dbdf191f64b5fc5e2ab47b57f7f7276cd419c17a3ca8e1b939ae49e4",
                    "88acba6b965610b5480109c8b17b80e1b7b750dfc7598d5d5011fd2dcc5600a3",
                    "2ef5b52a1ecc820e308aa342721aac0943bf6686b64b2579376504ccc493d97e",
                    "6aed3fb0f9cd71a43dd497f01f17c0e2cb3797aa2a2f256656168e6c496afc5f",
                    "b93246f6b1116398a346f1a641f3b041e989f7914f90cc2c7fff357876e506b5",
                    "0d334ba77c225bc307ba537152f3f1610e4eafe595f6d9d90d11faa933a15ef1",
                    "369546868a7f3a45a96768d40fd9d03412c091c6315cf4fde7cb68606937380d",
                    "b2eaaa707b4c4185c32eddcdd306705e4dc1ffc872eeee475a64dfac86aba41c",
                    "0618983f8741c5ef68d3a101e8a3b8cac60c905c15fc910840b94c00a0b9d0",
                ),
                concat!(
                    "0aab4c900501b3e24d7cdf4663326a3a87df5e4843b2cbdb67cbf6e460fec350",
                    "aa5371b1508f9f4528ecea23c436d94b5e8fcd4f681e30a6ac00a9704a188a03",
                ),
            ),
            (
                "833fe62409237b9d62ec77587520911e9a759cec1d19755b7da901b96dca3d42",
                "ec172b93ad5e563bf4932c70e1245034c35467ef2efd4d64ebf819683467e2bf",
                concat!(
                    "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a",
                    "2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
                ),
                concat!(
                    "dc2a4459e7369633a52b1bf277839a00201009a3efbf3ecb69bea2186c26b589",
                    "09351fc9ac90b3ecfdfbc7c66431e0303dca179c138ac17ad9bef1177331a704",
                ),
            ),
        ] {
            let seed = base64(&hex(seed));
            let public_key = base64(&hex(public_key));
            let signature = base64(&hex(signature));
            let message = hex(message);
            assert_eq!(ed25519::derive_public_key(&seed).unwrap(), public_key);
            assert_eq!(ed25519::sign(&seed, &message).unwrap(), signature);
            assert!(ed25519::verify(&public_key, &message, &signature).unwrap());
        }
    }

    #[test]
    fn ed25519_exports_round_trip_and_reject_tampering() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        for name in [
            "ed25519_generate_secret_key",
            "ed25519_derive_public_key",
            "ed25519_sign",
            "ed25519_verify",
        ] {
            assert!(matches!(
                vm.load_ext("librust_g.so", name).unwrap(),
                Value::External(_)
            ));
        }
        let seed = call(&mut vm, "ed25519_generate_secret_key", &[]);
        let other_seed = call(&mut vm, "ed25519_generate_secret_key", &[]);
        assert_eq!(decode_base64(&seed).unwrap().len(), 32);
        assert_ne!(seed, other_seed);
        let public_key = call(&mut vm, "ed25519_derive_public_key", &[&seed]);
        let other_key = call(&mut vm, "ed25519_derive_public_key", &[&other_seed]);
        let message = "消息 signed by rust-g";
        let signature = call(&mut vm, "ed25519_sign", &[&seed, message]);
        let mut tampered = decode_base64(&signature).unwrap();
        assert_eq!(tampered.len(), 64);
        tampered[40] ^= 1;
        assert_eq!(
            call(
                &mut vm,
                "ed25519_verify",
                &[&public_key, message, &signature]
            ),
            "true"
        );
        for (key, text, sig) in [
            (public_key.as_str(), "changed", signature.as_str()),
            (&other_key, message, &signature),
            (&public_key, message, &base64(&tampered)),
        ] {
            assert_eq!(call(&mut vm, "ed25519_verify", &[key, text, sig]), "false");
        }

        // With a weak identity key, S = 1 and R = B satisfy the equation.
        let mut identity = [0; 32];
        identity[0] = 1;
        let mut forged = [0x66; 64];
        forged[0] = 0x58;
        forged[32..].fill(0);
        forged[32] = 1;
        assert_eq!(
            call(
                &mut vm,
                "ed25519_verify",
                &[&base64(&identity), message, &base64(&forged)]
            ),
            "false"
        );

        // A scalar greater than or equal to L is an invalid signature.
        tampered[32..].fill(0xff);
        assert_eq!(
            call(
                &mut vm,
                "ed25519_verify",
                &[&public_key, message, &base64(&tampered)]
            ),
            "false"
        );
    }

    #[test]
    fn ed25519_exports_report_malformed_inputs() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        let seed = base64(&[0; 32]);
        let public_key = call(&mut vm, "ed25519_derive_public_key", &[&seed]);

        assert_eq!(
            call(&mut vm, "ed25519_derive_public_key", &["!"]),
            "ERROR: Invalid symbol 33, offset 0."
        );
        assert_eq!(
            call(&mut vm, "ed25519_derive_public_key", &["AA"]),
            "ERROR: Invalid padding"
        );
        assert_eq!(
            call(&mut vm, "ed25519_derive_public_key", &["AB=="]),
            "ERROR: Invalid last symbol 66, offset 1."
        );
        assert_eq!(
            call(&mut vm, "ed25519_sign", &["AA==", "message"]),
            "ERROR: Invalid ed25519 secret key length: expected 32 bytes, got 1."
        );
        assert_eq!(
            call(&mut vm, "ed25519_verify", &["", "message", ""]),
            "ERROR: Invalid ed25519 public key length: expected 32 bytes, got 0."
        );
        let mut invalid_point = [0; 32];
        invalid_point[0] = 2; // There is no Edwards point with y = 2.
        assert_eq!(
            call(
                &mut vm,
                "ed25519_verify",
                &[&base64(&invalid_point), "message", ""]
            ),
            "ERROR: signature error: Cannot decompress Edwards point"
        );
        assert_eq!(
            call(&mut vm, "ed25519_verify", &[&public_key, "message", ""]),
            "ERROR: Invalid ed25519 signature length: expected 64 bytes, got 0."
        );
    }

    #[test]
    fn iconforge_jobs_survive_cleanup_until_the_first_claim() {
        let root = tempfile::tempdir().unwrap();
        let icon = root.path().join("base.dmi");
        crate::gags::write_test_icon(&icon);
        let mut vm = world(root.path());
        let cfg = root.path().to_str().unwrap();
        let load = call(&mut vm, "iconforge_load_gags_config_async",
            &[cfg, crate::gags::TEST_CONFIG, icon.to_str().unwrap()]);
        assert_eq!(await_job(&mut vm, &load), "OK");
        assert_eq!(call(&mut vm, "iconforge_check", &[&load]), "NO SUCH JOB");

        let mut jobs = Vec::new();
        let mut previous = load.parse::<u64>().unwrap();
        for idx in 0..24 {
            let path = root.path().join(format!("output/{idx}.dmi"));
            let id = call(&mut vm, "iconforge_gags_async", &[cfg, "#a04020", path.to_str().unwrap()]);
            let number = id.parse::<u64>().unwrap();
            assert!(number > previous);
            previous = number;
            jobs.push((id, path));
        }
        // A separate VM may start jobs on the same process.
        let mut second_vm = world(root.path());
        let second = second_vm.start_rustg_job(|| "other VM".into());
        let second = second_vm.flat(&second);
        assert!(second.parse::<u64>().unwrap() > previous);
        assert_eq!(call(&mut vm, "iconforge_check", &[&second]), "NO SUCH JOB");
        assert_eq!(await_job(&mut second_vm, &second), "other VM");

        let limit = Instant::now() + Duration::from_secs(10);
        while !jobs.iter().all(|(_, path)| path.is_file()) {
            assert!(Instant::now() < limit, "DMI jobs did not publish their output");
            std::thread::sleep(Duration::from_millis(1));
        }
        while call(&mut vm, "iconforge_cleanup", &[]) == "Skipped, cache in use" {
            assert!(Instant::now() < limit, "iconforge cache is still in use");
            std::thread::yield_now();
        }
        for (id, path) in jobs.into_iter().rev() {
            assert_eq!(await_job(&mut vm, &id), "OK");
            assert_eq!(call(&mut vm, "iconforge_check", &[&id]), "NO SUCH JOB");
            let dmi = crate::icons::load(path.to_str().unwrap()).unwrap();
            let pixels = dmi.state("painted").unwrap().at(0, 0);
            assert_eq!(pixels[0], lodepng::RGBA::new(0xa0, 0x40, 0x20, 255));
        }
        let path = root.path().join("output/after_cleanup.dmi");
        assert_eq!(call(&mut vm, "iconforge_gags", &[cfg, "#ffffff", path.to_str().unwrap()]), "OK");
        assert!(path.is_file());
    }

    #[test]
    fn job_pending_panic_and_first_claim_statuses() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        let (proceed, wait) = mpsc::channel();
        let id = vm.start_rustg_job(move || {
            wait.recv().unwrap();
            "finished".into()
        });
        let id = vm.flat(&id);
        for _ in 0..2 {
            assert_eq!(call(&mut vm, "iconforge_check", &[&id]), "NO RESULTS YET");
        }
        proceed.send(()).unwrap();
        assert_eq!(await_job(&mut vm, &id), "finished");
        assert_eq!(call(&mut vm, "iconforge_check", &[&id]), "NO SUCH JOB");

        let id = vm.start_rustg_job(|| panic!("job failed"));
        let id = vm.flat(&id);
        assert_eq!(await_job(&mut vm, &id), "JOB PANICKED");
        assert_eq!(call(&mut vm, "iconforge_check", &[&id]), "NO SUCH JOB");
    }

    #[test]
    fn worley_uses_stock_dimensions_and_distance_rule() {
        let args = |values: [&str; 6]| values.map(str::to_owned);
        let grid = worley_generate(&args(["17", "10", "30", "53", "5", "10"])).unwrap();
        assert_eq!(grid.len(), 53 * 53);
        assert!(grid.bytes().all(|cell| matches!(cell, b'0' | b'1')));
        for (threshold, expected) in [("0", b'1'), ("100000", b'0')] {
            let grid = worley_generate(&args(["3", threshold, "100", "10", "2", "4"])).unwrap();
            assert_eq!(grid.len(), 10 * 10);
            assert!(grid.bytes().any(|cell| cell == expected));
            if expected == b'0' {
                assert!(grid.bytes().all(|cell| cell == expected));
            }
        }
        assert!(worley_generate(&args(["0", "10", "5", "12", "4", "6"])).is_none());

        // A Manhattan tie can yield a smaller second Euclidean distance.
        let points = [(3, 0), (1, 2), (4, 0)];
        assert!(!worley_cell(0, 0, &points, 0.0));
        assert!(worley_cell(0, 0, &[(0, 0), (3, 4)], 4.99));
        assert!(!worley_cell(0, 0, &[(0, 0), (3, 4)], 5.0));
    }

    #[test]
    fn acreplace_uses_wrapper_order_match_mode_and_anchoring() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        let patterns = r#"["a","ab"]"#;
        let replacements = r#"["one","two"]"#;

        for (mode, expected) in [("Standard", "oneB"), ("LeftmostFirst", "oneB"), ("LeftmostLongest", "two")] {
            let options = json!({"match_kind": mode, "ascii_case_insensitive": 1}).to_string();
            assert_eq!(call(&mut vm, "setup_acreplace_with_options", &["test", &options, patterns, replacements]), "");
            assert_eq!(call(&mut vm, "acreplace", &["test", "AB"]), expected);
        }
        let anchored = r#"{"anchored":1,"match_kind":"LeftmostLongest"}"#;
        assert_eq!(call(&mut vm, "setup_acreplace_with_options", &["test", patterns, replacements, anchored]), "");
        assert_eq!(call(&mut vm, "acreplace", &["test", "xab"]), "xab");
        assert_eq!(call(&mut vm, "acreplace", &["test", "abab"]), "twoab");
        assert_eq!(call(&mut vm, "acreplace_with_replacements", &["test", "ab ab", r#"["x","y"]"#]), "y ab");
        assert_eq!(call(&mut vm, "acreplace_with_replacements", &["test", "ab", "[]"]), "");
        assert_eq!(call(&mut vm, "setup_acreplace", &["test", patterns, replacements]), "");
        assert_eq!(call(&mut vm, "acreplace", &["test", "ab"]), "oneb");
        assert_eq!(call(&mut vm, "acreplace", &["test", "AB"]), "AB");
        assert_eq!(call(&mut vm, "setup_acreplace", &["test", anchored, patterns, replacements]), "");
        assert_eq!(call(&mut vm, "acreplace", &["test", "abab"]), "twoab");
        assert_eq!(call(&mut vm, "acreplace", &["missing", "ab"]), "");
        assert_eq!(call(&mut vm, "setup_acreplace_with_options", &["empty", "[]", patterns, "[]"]), "");
        assert_eq!(call(&mut vm, "acreplace_with_replacements", &["empty", "ab", replacements]), "oneb");
    }

    #[test]
    fn timestamp_formats_fixed_offsets_and_strftime() {
        let now = DateTime::parse_from_rfc3339("2026-01-01T02:03:04.567890Z").unwrap().to_utc();
        assert_eq!(formatted_timestamp(now, "%F %T%.3f %:z %a %%", "-4").as_deref(),
            Some("2025-12-31 22:03:04.567 -04:00 Wed %"));
        assert_eq!(formatted_timestamp(now, "%Y-%j %H %z", "8").as_deref(),
            Some("2026-001 10 +0800"));
        assert_eq!(formatted_timestamp(now, "%s", "0").as_deref(),
            Some(now.timestamp().to_string().as_str()));
        for invalid in ["UTC", "24", "2147483647", "1.5"] {
            assert_eq!(formatted_timestamp(now, "%F", invalid), None);
        }
        assert_eq!(formatted_timestamp(now, "%Q", "0"), None);
        let local = formatted_timestamp(now, "%:z", "").unwrap();
        assert_eq!(local.len(), 6);
        assert_eq!(local.as_bytes()[3], b':');
    }

    #[test]
    fn astar_matches_wrapper_schema_mutations_and_reversed_route() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        let nodes = r#"[
            {"unique_id":0,"x":0,"y":0,"z":1,"connected_nodes_id":[1,2]},
            {"unique_id":1,"x":1,"y":0,"z":1,"connected_nodes_id":[0,3]},
            {"unique_id":2,"x":0,"y":9,"z":1,"connected_nodes_id":[0,3]},
            {"unique_id":3,"x":2,"y":0,"z":1,"connected_nodes_id":[1,2]},
            {"unique_id":4,"x":2,"y":0,"z":2,"connected_nodes_id":[]}
        ]"#;
        assert_eq!(call(&mut vm, "register_nodes_astar", &[nodes]), "1");
        assert_eq!(call(&mut vm, "generate_path_astar", &["0", "3"]), "[3,1,0]");
        assert_eq!(call(&mut vm, "generate_path_astar", &["3", "3"]), "[3]");
        assert_eq!(call(&mut vm, "generate_path_astar", &["0", "4"]), "No path found");
        assert_eq!(call(&mut vm, "generate_path_astar", &["0", "9"]), "Goal node not found");
        assert_eq!(call(&mut vm, "generate_path_astar", &["x", "3"]), "Invalid arguments");
        assert_eq!(call(&mut vm, "remove_node_astar", &["1"]), "1");
        assert_eq!(call(&mut vm, "remove_node_astar", &["1"]), "Node was not found");
        assert_eq!(call(&mut vm, "generate_path_astar", &["1", "3"]), "Starting node not found");
        assert_eq!(call(&mut vm, "generate_path_astar", &["0", "3"]), "[3,2,0]");
        let new = |id| json!({"unique_id": id, "x": 3, "y": 0, "z": 1, "connected_nodes_id": [3]}).to_string();
        assert_eq!(call(&mut vm, "add_node_astar", &[&new(1)]), "Nodes were not correctly indexed");
        assert_eq!(call(&mut vm, "add_node_astar", &[&new(5)]), "1");
        assert_eq!(call(&mut vm, "generate_path_astar", &["0", "5"]), "[5,3,2,0]");
        assert_eq!(call(&mut vm, "generate_path_astar", &["5", "0"]), "[0,2,3,5]");
    }

    const TOTP_SHA1_SEED: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[test]
    fn totp_matches_rfc_6238_vectors() {
        let keys = [
            TotpKey::parse("sha1", TOTP_SHA1_SEED).unwrap(),
            TotpKey::parse("sha256", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA====").unwrap(),
            TotpKey::parse("sha512", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA=").unwrap(),
        ];
        let vectors = [
            (59, ["94287082", "46119246", "90693936"]),
            (1_111_111_109, ["07081804", "68084774", "25091201"]),
            (1_111_111_111, ["14050471", "67062674", "99943326"]),
            (1_234_567_890, ["89005924", "91819424", "93441116"]),
            (2_000_000_000, ["69279037", "90698825", "38618901"]),
            (20_000_000_000, ["65353130", "77737706", "47863826"]),
        ];
        for (seconds, expected) in vectors {
            assert_eq!(keys.each_ref().map(|key| key.code(seconds / 30, 8)), expected);
        }
        assert_eq!(totp("sha1", TOTP_SHA1_SEED, None, 59), "287082");
        assert_eq!(totp("sha1", TOTP_SHA1_SEED, Some("1"), 59), r#"["755224","287082","359152"]"#);
        assert_eq!(totp("sha400", TOTP_SHA1_SEED, None, 59), "ERROR: InvalidAlgorithm");
        assert_eq!(totp("sha1", "bad", None, 59), "ERROR: BadSeed");
        assert_eq!(totp("sha1", TOTP_SHA1_SEED, Some("invalid"), 59), "ERROR: Tolerance not a valid integer");
        assert_eq!(totp_verify("sha1", TOTP_SHA1_SEED, "287082", "", 59), "true");
        assert_eq!(totp_verify("sha1", TOTP_SHA1_SEED, "359152", "1", 59), "true");
        assert_eq!(totp_verify("sha1", TOTP_SHA1_SEED, "359152", "0", 59), "false");
    }

    #[test]
    fn cuid2_exports_generate_lowercase_ids_of_requested_length() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        let mut ids = HashSet::default();
        for _ in 0..128 {
            let id = call(&mut vm, "cuid2", &[]);
            assert_eq!(id.len(), 24);
            assert!(id.as_bytes()[0].is_ascii_lowercase());
            assert!(id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
            assert!(ids.insert(id));
        }
        assert_eq!(call(&mut vm, "cuid2_len", &["2"]).len(), 2);
        assert_eq!(call(&mut vm, "cuid2_len", &["32"]).len(), 32);
        assert_eq!(call(&mut vm, "cuid2_len", &["bad"]), "");
    }

    #[test]
    fn qr_exports_match_stock_svg_and_render_matching_png_modules() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = world(root.path());
        // Rust-g 6.2.0 on BYOND 516.1689.
        let cases = [
            ("HELLO WORLD", "9ebaa366e158ef341f19aa9a32349b2d"),
            ("https://example.org/?id=12345678", "ee01ccbcfaa44fbde234072dbfb50fca"),
            ("01234567890123", "016c4d78f7b810d1f05b62e1b28af904"),
            ("日本語", "189bd3c0fe2b04fbbf821fb64b4828ea"),
            ("", "f916fff8e8470d886314b68df749e0d7"),
        ];
        for (index, (payload, expected)) in cases.into_iter().enumerate() {
            let svg = call(&mut vm, "create_qr_code_svg", &[payload]);
            assert_eq!(hash("md5", svg.as_bytes()).as_deref(), Some(expected));
            let path = root.path().join(format!("qr-{index}.png"));
            let path = path.to_str().unwrap();
            assert_eq!(call(&mut vm, "create_qr_code_png", &[path, payload]), path);
            let png = lodepng::decode32_file(path).unwrap();
            let code = QrMatrix::encode(payload.as_bytes()).unwrap();
            let width = code.pixel_width();
            assert_eq!((png.width, png.height), (width, width));
            assert_eq!(png.buffer.iter().take(width * QR_MODULE_SIZE * QR_QUIET_ZONE)
                .filter(|pixel| pixel.r == 255).count(), width * QR_MODULE_SIZE * QR_QUIET_ZONE);
            for (x, y) in code.dark_modules() {
                assert_eq!(png.buffer[y * width + x], lodepng::RGBA::new(0, 0, 0, 255));
            }
        }

        let full_size = QrMatrix::encode("7".repeat(5596).as_bytes()).unwrap();
        assert_eq!(full_size.size, 177);
        assert_eq!(call(&mut vm, "create_qr_code_svg", &[&"7".repeat(5597)]), QR_TOO_LONG);
        let invalid_path = root.path().join("missing-parent/qr.png");
        assert!(call(&mut vm, "create_qr_code_png", &[invalid_path.to_str().unwrap(), "abc"])
            .starts_with("Error: Could not write QR code image to path:"));
    }

    #[test]
    fn resp_codec_preserves_bytes_and_rejects_truncated_frames() {
        let mut out = Vec::new();
        write_resp_command(&mut out, &["LPUSH", "日本", "a\r\nb"]).unwrap();
        assert_eq!(out, "*3\r\n$5\r\nLPUSH\r\n$6\r\n日本\r\n$4\r\na\r\nb\r\n".as_bytes());
        assert_eq!(read_resp(&mut b"*2\r\n$1\r\nx\r\n$-1\r\n".as_slice()).unwrap(),
            Resp::Array(vec![Resp::Text("x".into()), Resp::Nil]));
        assert!(read_resp(&mut b"$4\r\nab\r\n".as_slice()).is_err());
        assert!(read_resp(&mut b"+OK\n".as_slice()).is_err());
    }

    #[test]
    fn reliable_queue_roundtrips_over_resp2() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mock = std::thread::spawn(move || {
            let expected = [
                None, // Connect probe.
                Some((vec!["LPUSH", "events", r#"{"n":1}"#, r#""two""#], ":2\r\n".to_owned())),
                Some((vec!["LPUSH", "events", r#""[{\"n\":3}]""#], ":3\r\n".to_owned())),
                Some((vec!["LRANGE", "events", "0", "-1"], "*2\r\n$5\r\n\"two\"\r\n$7\r\n{\"n\":1}\r\n".to_owned())),
                Some((vec!["LPOP", "events"], "$5\r\n\"two\"\r\n".to_owned())),
                Some((vec!["LPOP", "events", "2"], "*1\r\n$7\r\n{\"n\":1}\r\n".to_owned())),
                Some((vec!["LPOP", "events", "2"], "*-1\r\n".to_owned())),
                Some((vec!["LPOP", "events"], "$-1\r\n".to_owned())),
                Some((vec!["LRANGE", "wrong-type", "0", "-1"], "-WRONGTYPE Operation against a key holding the wrong kind of value\r\n".to_owned())),
            ];
            for request in expected {
                let mut stream = BufReader::new(listener.accept().unwrap().0);
                stream.get_ref().set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let expect = |stream: &mut BufReader<TcpStream>, args: &[&str]| {
                    let expected = Resp::Array(args.iter().map(|arg| Resp::Text((*arg).into())).collect());
                    assert_eq!(read_resp(stream).unwrap(), expected);
                };
                expect(&mut stream, &["AUTH", "goon", "a+b:c"]);
                stream.get_mut().write_all(b"+OK\r\n").unwrap();
                expect(&mut stream, &["SELECT", "3"]);
                stream.get_mut().write_all(b"+OK\r\n").unwrap();
                if let Some((args, response)) = request {
                    expect(&mut stream, &args);
                    stream.get_mut().write_all(response.as_bytes()).unwrap();
                }
            }
        });

        let mut queue = RedisQueue::default();
        let json = |out: String| serde_json::from_str::<Json>(&out).unwrap();
        assert_eq!(json(queue.lrange("events", "", "")), json!({"success": false, "content": "Not Connected"}));
        assert_eq!(json(queue.connect(&format!("redis://goon:a+b%3Ac@{address}/3"))), json!({"success": true, "content": ""}));
        assert_eq!(json(queue.lpush("events", r#"[{"n":1},"two"]"#))["content"], 2);
        assert_eq!(json(queue.lpush("events", &json!("[{\"n\":3}]").to_string()))["content"], 3);
        assert_eq!(json(queue.lrange("events", "bad", "-1"))["content"], json!(["\"two\"", "{\"n\":1}"]));
        assert_eq!(json(queue.lpop("events", ""))["content"], "\"two\"");
        assert_eq!(json(queue.lpop("events", "2"))["content"], json!(["{\"n\":1}"]));
        assert_eq!(json(queue.lpop("events", "2"))["content"], json!([]));
        assert_eq!(json(queue.lpop("events", ""))["success"], false);
        assert_eq!(json(queue.lrange("wrong-type", "", ""))["content"],
            "Failed to perform LRANGE operation: WRONGTYPE: Operation against a key holding the wrong kind of value");
        assert_eq!(json(queue.lpush("events", "bad"))["success"], false);
        assert_eq!(json(queue.disconnect())["success"], true);
        assert_eq!(json(queue.lrange("events", "", ""))["content"], "Not Connected");
        mock.join().unwrap();
    }
}

pub(crate) fn reset_round(){RUSTG_LOGS.with_borrow_mut(|x|x.clear());}
