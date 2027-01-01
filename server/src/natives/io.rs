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
            Value::Resource(file) => {
                if let ResourceFile::Filesystem(ref raw) = file {
                    if !crate::ops_guards::read_path_allowed(raw.as_ref(), &self.rsc_root)
                        && self.compiled_browser_resource(file).ok().flatten().is_none()
                    {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            "path traversal blocked in --ultrasafe mode",
                        ));
                    }
                }
                self.read_resource(file)
            }
            other => {
                let p = path_of(self, other);
                if !crate::ops_guards::read_path_allowed(&p, &self.rsc_root) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "path traversal blocked in --ultrasafe mode",
                    ));
                }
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
                    if !crate::ops_guards::read_path_allowed(&p, &self.rsc_root) {
                        return Ok(Some(Value::bool(false)));
                    }
                    let resolved = self.resolve_prompt_fs_path(&p);
                    let path = resolved.as_path();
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
                if crate::ops_guards::security_mode() == crate::ops_guards::SecurityMode::Ultrasafe {
                    self.warn_once("fdel-ultrasafe", "fdel() is blocked in --ultrasafe mode");
                    return Ok(Some(Value::bool(false)));
                }
                let p = path_of(self, &arg(a, 0));
                if crate::prompt_upload::is_prompt_traversal(&p) {
                    return Ok(Some(Value::bool(false)));
                }
                let resolved = self.resolve_prompt_fs_path(&p);
                let check_path = resolved.to_string_lossy();
                if !crate::ops_guards::write_path_allowed(&check_path, &self.rsc_root, false) {
                    self.warn_once("fdel-safe-path", "fdel() blocked path outside world directory");
                    return Ok(Some(Value::bool(false)));
                }
                if self.standby_mode && crate::standby::overlay_active() {
                    self.snapshot_file_icons(&p);
                    let removed = crate::standby::overlay_delete(resolved.as_path())
                        .unwrap_or_else(|| crate::standby::abort_standby(&format!("fdel outside sandbox: {p}")));
                    if removed { crate::icons::invalidate(&p); }
                    return Ok(Some(Value::bool(removed)));
                }
                // A trailing slash makes symlink_metadata follow directory links.
                let trimmed_str = p.trim_end_matches('/');
                let trimmed = self.resolve_prompt_fs_path(trimmed_str);
                let path = if p.ends_with('/') && trimmed.is_symlink() {
                    trimmed.as_path()
                } else {
                    resolved.as_path()
                };
                self.snapshot_file_icons(&p);
                let removed = self.ext.sf.io_delete(path);
                if removed { crate::icons::invalidate(&p); }
                Value::bool(removed)
            }
            "fcopy" => {
                if crate::ops_guards::security_mode() == crate::ops_guards::SecurityMode::Ultrasafe {
                    self.warn_once("fcopy-ultrasafe", "fcopy() is blocked in --ultrasafe mode");
                    return Ok(Some(Value::bool(false)));
                }
                let source = self.icon_var_value(arg(a, 0));
                let (from_raw, to) = (path_of(self, &source), path_of(self, &arg(a, 1)));
                if !crate::ops_guards::write_path_allowed(&to, &self.rsc_root, true) {
                    self.warn_once("fcopy-safe-path", "fcopy() blocked destination outside world directory");
                    return Ok(Some(Value::bool(false)));
                }
                let from_resolved = self.resolve_prompt_fs_path(&from_raw);
                let from = from_resolved.as_path();
                if self.standby_mode && crate::standby::overlay_active() {
                    self.snapshot_file_icons(&to);
                    let src_read = if matches!(&source, Value::Resource(ResourceFile::Cached(_))) {
                        None
                    } else {
                        Some(crate::standby::overlay_read_path(from))
                    };
                    let staged = crate::standby::overlay_write_path(std::path::Path::new(&to))
                        .unwrap_or_else(|| crate::standby::abort_standby(&format!("fcopy outside sandbox: {to}")));
                    let result = match &source {
                        Value::Resource(file @ ResourceFile::Cached(_)) => {
                            self.read_resource(file).and_then(|bytes| std::fs::write(&staged, bytes))
                        }
                        _ => match src_read.unwrap() {
                            crate::standby::OverlayRead::Deleted => {
                                Err(std::io::Error::new(std::io::ErrorKind::NotFound, "deleted"))
                            }
                            crate::standby::OverlayRead::Overlay(src) => {
                                if src == staged { Ok(()) } else { std::fs::copy(&src, &staged).map(|_| ()) }
                            }
                            crate::standby::OverlayRead::Real => std::fs::copy(from, &staged).map(|_| ()),
                        },
                    };
                    let copied = result.is_ok();
                    if copied || std::fs::File::create(&staged).is_ok() {
                        crate::icons::invalidate(&to);
                    }
                    return Ok(Some(Value::bool(copied)));
                }
                if !matches!(&source, Value::Resource(ResourceFile::Cached(_))) {
                    self.ext.sf.io_flush_path(from);
                }
                self.ext.sf.io_before_overwrite(std::path::Path::new(&to));
                if let Some(parent) = std::path::Path::new(&to).parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                self.snapshot_file_icons(&to);
                let result = match &source {
                    Value::Resource(file @ ResourceFile::Cached(_)) => self.read_resource(file)
                        .and_then(|bytes| std::fs::write(&to, bytes)),
                    _ => std::fs::copy(from, &to).map(|_| ()),
                };
                // DreamDaemon opens/truncates the destination even for an absent source.
                if result.is_err() && std::fs::metadata(from).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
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
                if !crate::ops_guards::read_path_allowed(dir, &self.rsc_root) {
                    return Ok(Some(Value::list(Vec::new())));
                }
                crate::standby::opened(std::path::Path::new(dir));
                self.ext.sf.io_flush_dir(std::path::Path::new(dir));
                // BYOND returns the native directory enumeration in that order.
                let mut raw_names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten()
                    .filter_map(|entry| {
                        let mut name = entry.file_name().to_string_lossy().into_owned();
                        if name == ".dmrun-standby" || !name.starts_with(prefix) {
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
                if crate::ops_guards::security_mode() == crate::ops_guards::SecurityMode::Ultrasafe {
                    self.warn_once("text2file-ultrasafe", "text2file() is blocked in --ultrasafe mode");
                    return Ok(Some(Value::bool(false)));
                }
                let p = path_of(self, &arg(a, 1));
                if !crate::ops_guards::write_path_allowed(&p, &self.rsc_root, true) {
                    self.warn_once("text2file-safe-path", "text2file() blocked path outside world directory");
                    return Ok(Some(Value::bool(false)));
                }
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
                if !crate::ops_guards::read_path_allowed(&p, &self.rsc_root) {
                    return Ok(Some(Value::Null));
                }
                if crate::prompt_upload::is_prompt_traversal(&p) {
                    return Ok(Some(Value::Null));
                }
                let resolved = self.resolve_prompt_fs_path(&p);
                let path = resolved.as_path();
                self.ext.sf.io_flush_path(path);
                std::fs::metadata(path)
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
            v if matches!(&v, Value::Icon(_))
                || matches!(&v, Value::Ref(_) if self.type_path_of(&v) == Some("/icon")) =>
            {
                match self.icon_var_value(v) {
                    res @ (Value::Resource(ResourceFile::Filesystem(_)) | Value::Text(_)) => {
                        self.copy_resource(res)
                    }
                    other => other,
                }
            }
            v @ (Value::Resource(_) | Value::Text(_)) => {
                let from = path_of(self, &v);
                if crate::prompt_upload::is_prompt_traversal(&from) {
                    return Value::Null;
                }
                let from_resolved = self.resolve_prompt_fs_path(&from);
                let from_path = from_resolved.as_path();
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
    fn fexists_sees_external_changes_after_the_writer_goes_idle() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vm = test_vm(tmp.path());
        let exists = |vm: &mut Vm, path: &std::path::Path| {
            let args = [Value::str(path.to_str().unwrap())];
            vm.ext_io("fexists", &args).unwrap().unwrap().truthy()
        };

        let log = tmp.path().join("probe.log");
        let args = [Value::str("queued"), Value::str(log.to_str().unwrap())];
        assert!(vm.ext_io("text2file", &args).unwrap().unwrap().truthy());
        assert!(exists(&mut vm, &log));
        vm.ext.sf.io_flush_all();
        assert!(exists(&mut vm, &log));

        let other = tmp.path().join("other.txt");
        assert!(!exists(&mut vm, &other));
        std::fs::write(&other, "created externally").unwrap();
        assert!(exists(&mut vm, &other));
        std::fs::remove_file(&other).unwrap();
        assert!(!exists(&mut vm, &other));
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

    #[test]
    fn standby_spritesheet_fcopy_strip_icon_fdel_fcopy_rsc_preserves_and_caches() {
        let tmp = tempfile::tempdir().unwrap();
        let dme = tmp.path().join("standby_io_test.dme");
        std::fs::write(&dme, "").unwrap();
        let vm = Box::new(test_vm(tmp.path()));
        let sources = crate::standby::Sources::new(&dme, None, &vm.ctx);
        let root_path = tmp.path().to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let tx = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));

        let make_tx = std::sync::Arc::clone(&tx);
        let make = std::sync::Arc::new(move || -> anyhow::Result<Box<Vm>> {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                assert!(crate::standby::overlay_active(), "standby overlay must be active");
                let mut vm = test_vm(&root_path);
                vm.standby_mode = true;
                let pid = std::process::id();
                let src_path = format!("data/spritesheets/dmrun_test_src_{pid}.png");
                let sheet_path = format!("data/spritesheets/dmrun_test_sheet_{pid}.png");
                let sheet_path2 = format!("data/spritesheets/dmrun_test_sheet2_{pid}.png");
                let sheet_path3 = format!("data/spritesheets/dmrun_test_sheet3_{pid}.png");

                // 1. Create a 2x2 PNG in the standby overlay, fcopy it, strip metadata,
                //    load as a lazy /icon, delete the temp file, then fcopy_rsc(icon).
                let res = vm.call_ext(
                    "rust_g",
                    "dmi_create_png",
                    &[
                        Value::str(&src_path),
                        Value::str("2"),
                        Value::str("2"),
                        Value::str("#ff0000#00ff00#0000ff#ffffff"),
                    ],
                    Value::Null,
                ).unwrap();
                assert_eq!(vm.flat(&res).as_ref(), "");

                assert!(vm.ext_io("fcopy", &[Value::str(&src_path), Value::str(&sheet_path)]).unwrap().unwrap().truthy());
                let strip = vm.call_ext(
                    "rust_g",
                    "dmi_strip_metadata",
                    &[Value::str(&sheet_path)],
                    Value::Null,
                ).unwrap();
                assert_eq!(vm.flat(&strip).as_ref(), "");

                let icon_ty = vm.find_type("/icon").unwrap();
                let icon_id = vm.instantiate(icon_ty).unwrap();
                vm.icon_init(icon_id, &[Value::str(&sheet_path)]).unwrap();
                assert_eq!(vm.icon_method(icon_id, "Width", &[]).unwrap().as_num(), Some(2.0));
                assert_eq!(vm.icon_method(icon_id, "Height", &[]).unwrap().as_num(), Some(2.0));

                assert!(vm.ext_io("fdel", &[Value::str(&sheet_path)]).unwrap().unwrap().truthy());
                assert!(!vm.ext_io("fexists", &[Value::str(&sheet_path)]).unwrap().unwrap().truthy());
                // Snapshotted icon retains its dimensions after fdel in standby.
                assert_eq!(vm.icon_method(icon_id, "Width", &[]).unwrap().as_num(), Some(2.0));
                assert_eq!(vm.icon_method(icon_id, "Height", &[]).unwrap().as_num(), Some(2.0));

                let copied = vm.copy_resource(Value::Ref(icon_id));
                let Value::Resource(ref rsc @ ResourceFile::Cached(_)) = copied else {
                    panic!("expected Cached resource from fcopy_rsc(/icon), got {copied:?}");
                };
                let bytes = vm.read_resource(rsc).expect("cached resource must be readable in standby");
                assert!(!bytes.is_empty());
                assert_ne!(hash("md5", &bytes).as_deref(), Some("d41d8cd98f00b204e9800998ecf8427e"));
                let decoded = lodepng::decode32(&bytes).expect("cached resource must be valid PNG/DMI");
                assert_eq!((decoded.width, decoded.height), (2, 2));

                // 2. fcopy_rsc(/icon) on a still-lazy filesystem /icon MUST copy into cache
                //    as ResourceFile::Cached so a subsequent fdel cannot break it.
                assert!(vm.ext_io("fcopy", &[Value::str(&src_path), Value::str(&sheet_path2)]).unwrap().unwrap().truthy());
                let lazy_id = vm.instantiate(icon_ty).unwrap();
                vm.icon_init(lazy_id, &[Value::str(&sheet_path2)]).unwrap();
                let copied2 = vm.copy_resource(Value::Ref(lazy_id));
                let Value::Resource(ref rsc2 @ ResourceFile::Cached(_)) = copied2 else {
                    panic!("expected Cached resource from fcopy_rsc(lazy /icon), got {copied2:?}");
                };
                assert!(vm.ext_io("fdel", &[Value::str(&sheet_path2)]).unwrap().unwrap().truthy());
                let bytes2 = vm.read_resource(rsc2).expect("cached copy must survive fdel of source");
                assert_eq!(lodepng::decode32(&bytes2).unwrap().width, 2);

                // 3. In standby, rust_g writes (dmi_resize_png) snapshot existing lazy icons
                //    before modifying and invalidate icons::FILES by logical path afterwards.
                assert!(vm.ext_io("fcopy", &[Value::str(&src_path), Value::str(&sheet_path3)]).unwrap().unwrap().truthy());
                let before_id = vm.instantiate(icon_ty).unwrap();
                vm.icon_init(before_id, &[Value::str(&sheet_path3)]).unwrap();
                assert_eq!(vm.icon_method(before_id, "Width", &[]).unwrap().as_num(), Some(2.0));

                let resize = vm.call_ext(
                    "rust_g",
                    "dmi_resize_png",
                    &[Value::str(&sheet_path3), Value::str("4"), Value::str("4"), Value::str("nearest")],
                    Value::Null,
                ).unwrap();
                assert_eq!(vm.flat(&resize).as_ref(), "");
                // Existing icon keeps 2x2 snapshot; new icon sees invalidated 4x4 file.
                assert_eq!(vm.icon_method(before_id, "Width", &[]).unwrap().as_num(), Some(2.0));
                let after_id = vm.instantiate(icon_ty).unwrap();
                vm.icon_init(after_id, &[Value::str(&sheet_path3)]).unwrap();
                assert_eq!(vm.icon_method(after_id, "Width", &[]).unwrap().as_num(), Some(4.0));
                assert_eq!(vm.icon_method(after_id, "Height", &[]).unwrap().as_num(), Some(4.0));

                // Real workspace must remain completely untouched.
                assert!(!std::path::Path::new(&src_path).exists());
                assert!(!std::path::Path::new(&sheet_path).exists());
                assert!(!std::path::Path::new(&sheet_path2).exists());
                assert!(!std::path::Path::new(&sheet_path3).exists());
            }));
            let outcome = result.map_err(|p| {
                p.downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_string()))
                    .unwrap_or_else(|| "panic in standby test".to_string())
            });
            if let Some(sender) = make_tx.lock().unwrap().take() {
                let _ = sender.send(outcome);
            }
            anyhow::bail!("standby test worker complete")
        });

        let drive = Box::new(move |_vm: &mut Vm, planner: &mut crate::standby::Planner, _| -> anyhow::Result<()> {
            crate::standby::arm_with_reason("unit_test");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                planner.poll();
                if let Ok(outcome) = rx.try_recv() {
                    outcome.map_err(|e| anyhow::anyhow!(e))?;
                    return Ok(());
                }
                if std::time::Instant::now() > deadline {
                    anyhow::bail!("timed out waiting for standby overlay worker");
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });

        crate::standby::serve(
            vm,
            crate::standby::Mode::RoundEnd,
            Vec::new(),
            sources,
            crate::standby::BootReadTracker::default(),
            None,
            make,
            drive,
        )
        .unwrap();
    }

    #[test]
    fn prompt_upload_resolves_for_fcopy_rsc_ftime_fdel_when_cwd_differs_and_blocks_traversal() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = test_vm(root.path());

        let prompt_id = 888_421u64;
        let tok = crate::prompt_upload::register(prompt_id, "sound", crate::prompt_upload::MIN_MAX_BYTES);
        let payload = b"OggS-fcopy-rsc-test-payload";
        crate::prompt_upload::store_upload(root.path(), prompt_id, &tok, "track.ogg", payload).unwrap();
        let rel = crate::prompt_upload::take_uploaded(prompt_id, &tok).unwrap();
        crate::prompt_upload::unregister_token(prompt_id, &tok);

        // Ensure CWD does NOT contain `rel` while `rsc_root` does.
        assert!(!std::path::Path::new(&rel).exists());
        assert!(root.path().join(&rel).is_file());

        // ftime resolves against rsc_root for prompt-uploaded files.
        let rsc_val = Value::Resource(ResourceFile::Filesystem(rel.clone().into()));
        let mtime = vm.ext_io("ftime", std::slice::from_ref(&rsc_val)).unwrap().unwrap();
        assert!(matches!(mtime, Value::Num(n) if n.is_finite()), "expected ftime Num, got {mtime:?}");

        // fcopy_rsc resolves against rsc_root and caches the uploaded file bytes.
        let copied = vm.copy_resource(rsc_val.clone());
        let Value::Resource(ref cached @ ResourceFile::Cached(_)) = copied else {
            panic!("expected Cached resource from fcopy_rsc(prompt upload), got {copied:?}");
        };
        let cached_path = std::path::PathBuf::from(cached.as_ref());
        let read_back = vm.read_resource(cached).expect("cached copy readable");
        assert_eq!(read_back, payload);
        // Clean up the CWD cache file created by copy_resource.
        let _ = std::fs::remove_file(&cached_path);
        if let Some(parent) = cached_path.parent() {
            let _ = std::fs::remove_dir(parent);
            if let Some(grandparent) = parent.parent() {
                let _ = std::fs::remove_dir(grandparent);
            }
        }

        // Path traversal under tmp/dmrun-prompt/ must NOT read, stat, or delete outside prompt root.
        let secret = root.path().join("secret.txt");
        std::fs::write(&secret, b"do-not-touch").unwrap();
        let traversal = Value::str("tmp/dmrun-prompt/../../secret.txt");
        assert!(matches!(vm.ext_io("ftime", std::slice::from_ref(&traversal)).unwrap().unwrap(), Value::Null));
        assert!(!vm.ext_io("fdel", std::slice::from_ref(&traversal)).unwrap().unwrap().truthy());
        assert!(matches!(vm.copy_resource(traversal), Value::Null));
        assert!(secret.is_file(), "secret.txt outside prompt root must survive traversal attempt");

        // fdel on the legitimate prompt upload deletes the file inside rsc_root.
        assert!(vm.ext_io("fdel", std::slice::from_ref(&rsc_val)).unwrap().unwrap().truthy());
        assert!(!root.path().join(&rel).exists());
    }
}
