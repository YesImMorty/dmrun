use std::time::UNIX_EPOCH;
use crate::interp::*;
use crate::value::*;
use super::encoding::hash;
use super::time::BYOND_EPOCH_UNIX;
use super::util::arg;

/// Where fcopy_rsc() keeps its copies, relative to the game directory.
const RSC_COPY_DIR: &str = "data/dmrun-rsc";

pub(crate) fn path_of(vm: &Vm, v: &Value) -> String {
    match v {
        Value::Resource(r) => r.replace('\\', "/"),
        other => vm.flat(other).replace('\\', "/"),
    }
}

impl Vm {
    pub(crate) fn read_input_file(&self, value: &Value) -> std::io::Result<Vec<u8>> {
        match value {
            Value::Resource(file) => self.read_resource(file),
            other => {
                let p = path_of(self, other);
                let path = std::path::Path::new(&p);
                crate::standby::opened(path);
                if self.standby_mode && crate::standby::overlay_active() {
                    match crate::standby::overlay_read_path(path) {
                        crate::standby::OverlayRead::Deleted => {
                            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "deleted in standby"));
                        }
                        crate::standby::OverlayRead::Overlay(staged) => return std::fs::read(staged),
                        crate::standby::OverlayRead::Real => {}
                    }
                }
                if let Some(bytes) = self.ext.sf.io_latest_savefile_bytes(path) {
                    return Ok(bytes.to_vec());
                }
                self.ext.sf.io_flush_path(path);
                std::fs::read(path)
            }
        }
    }

    pub(crate) fn ext_io(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        if self.standby_mode && matches!(name, "fdel" | "fcopy" | "text2file") && !crate::standby::overlay_active() {
            crate::standby::abort_standby(&format!("io:{name}"));
        }
        let s = |vm: &Vm, i: usize| vm.flat(&arg(a, i));
        Ok(Some(match name {
            "file" => match arg(a, 0) {
                v @ Value::Resource(_) => v,
                path => Value::Resource(self.flat(&path).to_string().into()),
            },
            "isfile" => Value::bool(matches!(arg(a, 0), Value::Resource(_))),
            "fexists" => match a.first() {
                Some(value @ (Value::Text(_) | Value::Resource(ResourceFile::Filesystem(_)))) => {
                    let p = path_of(self, value);
                    let path = std::path::Path::new(&p);
                    crate::standby::opened(path);
                    if self.standby_mode && crate::standby::overlay_active() {
                        let exists = match crate::standby::overlay_read_path(path) {
                            crate::standby::OverlayRead::Deleted => false,
                            crate::standby::OverlayRead::Overlay(staged) => staged.exists(),
                            crate::standby::OverlayRead::Real => path.exists(),
                        };
                        Value::bool(exists)
                    } else {
                        Value::bool(self.ext.sf.io_path_pending_exists(path) || path.exists())
                    }
                }
                _ => Value::Null,
            },
            "fdel" => {
                let p = path_of(self, &arg(a, 0));
                if self.standby_mode && crate::standby::overlay_active() {
                    let removed = crate::standby::overlay_delete(std::path::Path::new(&p))
                        .unwrap_or_else(|| crate::standby::abort_standby(&format!("fdel outside sandbox: {p}")));
                    return Ok(Some(Value::bool(removed)));
                }
                // A trailing slash makes symlink_metadata follow directory links.
                let trimmed = std::path::Path::new(p.trim_end_matches('/'));
                let path = if p.ends_with('/') && trimmed.is_symlink() {
                    trimmed
                } else {
                    std::path::Path::new(&p)
                };
                self.snapshot_file_icons(&p);
                let removed = self.ext.sf.io_delete(path);
                if removed { crate::icons::invalidate(&p); }
                Value::bool(removed)
            }
            "fcopy" => {
                let source = self.icon_var_value(arg(a, 0));
                let (from, to) = (path_of(self, &source), path_of(self, &arg(a, 1)));
                if self.standby_mode && crate::standby::overlay_active() {
                    let staged = crate::standby::overlay_write_path(std::path::Path::new(&to))
                        .unwrap_or_else(|| crate::standby::abort_standby(&format!("fcopy outside sandbox: {to}")));
                    let result = match &source {
                        Value::Resource(file @ ResourceFile::Cached(_)) => {
                            self.read_resource(file).and_then(|bytes| std::fs::write(&staged, bytes))
                        }
                        _ => match crate::standby::overlay_read_path(std::path::Path::new(&from)) {
                            crate::standby::OverlayRead::Deleted => {
                                Err(std::io::Error::new(std::io::ErrorKind::NotFound, "deleted"))
                            }
                            crate::standby::OverlayRead::Overlay(src) => std::fs::copy(&src, &staged).map(|_| ()),
                            crate::standby::OverlayRead::Real => std::fs::copy(&from, &staged).map(|_| ()),
                        },
                    };
                    if result.is_err() {
                        let _ = std::fs::File::create(&staged);
                    }
                    return Ok(Some(Value::bool(result.is_ok())));
                }
                if !matches!(&source, Value::Resource(ResourceFile::Cached(_))) {
                    self.ext.sf.io_flush_path(std::path::Path::new(&from));
                }
                self.ext.sf.io_before_overwrite(std::path::Path::new(&to));
                if let Some(parent) = std::path::Path::new(&to).parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                self.snapshot_file_icons(&to);
                let result = match &source {
                    Value::Resource(file @ ResourceFile::Cached(_)) => self.read_resource(file)
                        .and_then(|bytes| std::fs::write(&to, bytes)),
                    _ => std::fs::copy(&from, &to).map(|_| ()),
                };
                // DreamDaemon opens/truncates the destination even for an absent source.
                if result.is_err() && std::fs::metadata(&from).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
                    if std::fs::File::create(&to).is_ok() { crate::icons::invalidate(&to); }
                }
                let copied = result.is_ok();
                if copied {
                    self.ext.sf.io_overwrite_completed(std::path::Path::new(&to), false);
                    crate::icons::invalidate(&to);
                }
                Value::bool(copied)
            }
            "flist" => {
                let path = match a.first() {
                    Some(Value::Text(path)) => path.as_str().replace('\\', "/"),
                    _ => String::new(),
                };
                let (dir, prefix) = path.rsplit_once('/').unwrap_or((".", &path));
                let dir = if dir.is_empty() { "/" } else { dir };
                crate::standby::opened(std::path::Path::new(dir));
                self.ext.sf.io_flush_dir(std::path::Path::new(dir));
                // BYOND returns the native directory enumeration in that order.
                let mut raw_names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten()
                    .filter_map(|entry| {
                        let mut name = entry.file_name().to_string_lossy().into_owned();
                        if !name.starts_with(prefix) {
                            return None;
                        }
                        if entry.path().is_dir() {
                            name.push('/');
                        }
                        Some(name)
                    })
                    .collect();
                if self.standby_mode && crate::standby::overlay_active() {
                    raw_names = crate::standby::overlay_flist(std::path::Path::new(dir), prefix, raw_names);
                }
                let names = raw_names.into_iter().map(|n| Value::str(&n)).collect();
                Value::list(names)
            }
            "file2text" => match self.read_input_file(&arg(a, 0)) {
                Ok(b) => Value::str(&String::from_utf8_lossy(&b)),
                Err(_) => Value::Null,
            },
            "text2file" => {
                let p = path_of(self, &arg(a, 1));
                let text = s(self, 0);
                if self.standby_mode && crate::standby::overlay_active() {
                    let Some(staged) = crate::standby::overlay_write_path(std::path::Path::new(&p)) else {
                        // Early boot logging before log directory initialization can resolve to
                        // root paths like `"/foo.log"`. Match live unwritable-root behavior.
                        return Ok(Some(Value::bool(false)));
                    };
                    use std::io::Write;
                    let ok = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&staged)
                        .and_then(|mut f| writeln!(f, "{text}"))
                        .is_ok();
                    return Ok(Some(Value::bool(ok)));
                }
                let mut line = Vec::with_capacity(text.len() + 1);
                line.extend_from_slice(text.as_bytes());
                line.push(b'\n');
                let ok = self.ext.sf.io_append_text(std::path::Path::new(&p), line);
                Value::bool(ok)
            }
            "ftime" => {
                let p = path_of(self, &arg(a, 0));
                self.ext.sf.io_flush_path(std::path::Path::new(&p));
                std::fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| Value::Num(((d.as_secs_f64() - BYOND_EPOCH_UNIX) * 10.0) as f32))
                    .unwrap_or(Value::Null)
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn copy_resource(&mut self, value: Value) -> Value {
        // BYOND copies the file into the resource cache, so the source
        // may be deleted afterwards (tg does exactly that).
        match value {
            v @ Value::Resource(ResourceFile::Cached(_)) => v,
            v @ Value::Ref(_) if self.type_path_of(&v) == Some("/icon") => self.icon_var_value(v),
            v @ Value::Icon(_) => self.icon_var_value(v),
            v @ (Value::Resource(_) | Value::Text(_)) => {
                let from = path_of(self, &v);
                let from_path = std::path::Path::new(&from);
                crate::standby::opened(from_path);
                let bytes_res = if self.standby_mode && crate::standby::overlay_active() {
                    match crate::standby::overlay_read_path(from_path) {
                        crate::standby::OverlayRead::Deleted => {
                            Err(std::io::Error::new(std::io::ErrorKind::NotFound, "deleted"))
                        }
                        crate::standby::OverlayRead::Overlay(staged) => std::fs::read(&staged),
                        crate::standby::OverlayRead::Real => std::fs::read(from_path),
                    }
                } else {
                    self.ext.sf.io_flush_path(from_path);
                    std::fs::read(from_path)
                };
                match bytes_res {
                    Ok(bytes) => {
                        // Under the game directory (the cwd), so the client
                        // can fetch it from /rsc/ like any other icon.
                        let dir = std::path::Path::new(RSC_COPY_DIR);
                        if !self.standby_mode { let _ = std::fs::create_dir_all(dir); }
                        let digest = hash("md5", &bytes).unwrap_or_default();
                        let base = std::path::Path::new(&from).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let to = format!("{RSC_COPY_DIR}/{digest}-{base}");
                        if self.standby_mode && !std::path::Path::new(&to).exists() {
                            if crate::standby::overlay_active() {
                                if let Some(staged) = crate::standby::overlay_write_path(std::path::Path::new(&to)) {
                                    if std::fs::write(&staged, &bytes).is_ok() {
                                        return Value::cached_resource(to);
                                    }
                                }
                            }
                            crate::standby::abort_standby(&format!("copy_resource:{to}"));
                        }
                        if std::path::Path::new(&to).exists() || std::fs::write(&to, &bytes).is_ok() {
                            Value::cached_resource(to)
                        } else {
                            Value::Null
                        }
                    }
                    Err(_) => Value::Null,
                }
            }
            // Icons and other in-memory resources stay as they are.
            v => v,
        }
    }

    pub(crate) fn ext_winexists(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        let s = |vm: &Vm, i: usize| vm.flat(&arg(a, i));
        Ok(Some(match name {
            "winexists" => {
                // Skin/cloned controls first, then builtin browser controls, then dynamic tgui windows.
                let client = a.first().and_then(Value::as_ref).and_then(|id| {
                    let obj = self.obj(id)?;
                    match obj.kind {
                        Kind::Client => Some(id),
                        Kind::Mob => obj.vars.get_sym(sym::CLIENT).and_then(Value::as_ref)
                            .filter(|client| self.clients.contains_key(client)),
                        _ => None,
                    }
                });
                let Some(client) = client else { return err("bad client") };
                let id = s(self, 1).to_string();
                let lower = id.to_ascii_lowercase();
                if let Some(ty) = self.ext.client_controls.get(&client).and_then(|m| m.get(&lower)) {
                    Value::str(ty)
                } else if let Some(ty) = self.ext.skin_controls.get(&lower) {
                    Value::str(ty)
                } else {
                    Value::str(match lower.as_str() {
                        "browseroutput" | "statbrowser" => "BROWSER",
                        "mapwindow.map" | "map" => "MAP",
                        "mainwindow" | "mapwindow" => "MAIN",
                        _ if lower.starts_with("tgui-window-") => "MAIN",
                        _ => "",
                    })
                }
            }
            _ => return Ok(None),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_vm(root: &std::path::Path) -> Vm {
        Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            root.into(),
            Default::default(),
        )
    }

    #[test]
    fn async_text2file_preserves_order_and_read_after_write_coherence() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vm = test_vm(tmp.path());
        let log = tmp.path().join("logs/game.log");
        let log_val = Value::str(log.to_str().unwrap());

        for i in 0..200 {
            let line = Value::str(&format!("entry-{i:03}"));
            let ok = vm.ext_io("text2file", &[line, log_val.clone()]).unwrap().unwrap();
            assert!(ok.truthy());
        }

        // Immediate read-after-write via file2text, fexists, flist, fcopy, and ftime.
        assert!(vm.ext_io("fexists", std::slice::from_ref(&log_val)).unwrap().unwrap().truthy());
        let text = vm.ext_io("file2text", std::slice::from_ref(&log_val)).unwrap().unwrap();
        let expected: String = (0..200).map(|i| format!("entry-{i:03}\n")).collect();
        assert_eq!(vm.flat(&text).as_ref(), expected);

        let dir_arg = Value::str(&format!("{}/", tmp.path().join("logs").display()));
        let Value::List(entries) = vm.ext_io("flist", &[dir_arg]).unwrap().unwrap() else {
            panic!("expected list from flist");
        };
        assert!(entries.borrow().items.iter().any(|v| vm.flat(v).as_ref() == "game.log"));

        let copy = tmp.path().join("logs/game-copy.log");
        let copy_val = Value::str(copy.to_str().unwrap());
        assert!(vm.ext_io("fcopy", &[log_val.clone(), copy_val.clone()]).unwrap().unwrap().truthy());
        let copy_text = vm.ext_io("file2text", &[copy_val]).unwrap().unwrap();
        assert_eq!(vm.flat(&copy_text).as_ref(), expected);

        assert!(matches!(vm.ext_io("ftime", std::slice::from_ref(&log_val)).unwrap().unwrap(), Value::Num(_)));

        // Deleting an open log file closes the cached descriptor so a fresh append recreates it cleanly.
        assert!(vm.ext_io("fdel", std::slice::from_ref(&log_val)).unwrap().unwrap().truthy());
        assert!(!vm.ext_io("fexists", std::slice::from_ref(&log_val)).unwrap().unwrap().truthy());
        assert!(vm.ext_io("text2file", &[Value::str("after-delete"), log_val.clone()]).unwrap().unwrap().truthy());
        let after = vm.ext_io("file2text", std::slice::from_ref(&log_val)).unwrap().unwrap();
        assert_eq!(vm.flat(&after).as_ref(), "after-delete\n");

        // Writing under a regular file (ENOTDIR) returns false immediately.
        let invalid = Value::str(log.join("impossible.txt").to_str().unwrap());
        let bad = vm.ext_io("text2file", &[Value::str("nope"), invalid]).unwrap().unwrap();
        assert!(!bad.truthy());
    }
}
