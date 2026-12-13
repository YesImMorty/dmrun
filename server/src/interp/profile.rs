use super::*;
use std::time::Instant;

#[derive(Clone, Copy, Default)]
struct ProcSample {
    calls: u64,
    exclusive: u64,
    active: u64,
    elapsed: u64,
    overhead: u64,
}

#[derive(Default)]
pub(crate) struct Profile {
    pub(crate) enabled: bool,
    pub(crate) maps_enabled: bool,
    pub(crate) map_calls: u64,
    pub(crate) map_ns: u64,
    pub(crate) paused_ns: u64,
    generation: u64,
    procs: HashMap<(NodeIndex, &'static str), ProcSample>,
    by_id: Vec<ProcSample>,
}

impl Vm {
    pub(super) fn measure_proc<T>(&mut self, ty: NodeIndex, name: &'static str, body: impl FnOnce(&mut Vm) -> T) -> T {
        self.measure_proc_id(u32::MAX, ty, name, body)
    }

    pub(super) fn measure_proc_id<T>(
        &mut self,
        proc_id: u32,
        ty: NodeIndex,
        name: &'static str,
        body: impl FnOnce(&mut Vm) -> T,
    ) -> T {
        let start = Instant::now();
        let _prof = crate::profiler::enter_proc_with(|| {
            let o = self.type_path(ty).trim_end_matches('/');
            if o.is_empty() { format!("/proc/{name}") } else { format!("{o}/{name}") }
        });
        let previous = std::mem::take(&mut self.child_ns);
        let generation = self.profile.generation;
        let enabled = self.profile.enabled;
        let paused = self.profile.paused_ns;
        let result = body(self);
        let end = Instant::now();
        let elapsed = (end - start).as_nanos() as u64;
        let active = elapsed.saturating_sub(self.profile.paused_ns.saturating_sub(paused));
        let exclusive = active.saturating_sub(self.child_ns);
        self.child_ns = previous + active;
        if proc_stats_enabled() {
            let row = self.proc_stats.entry((ty, name)).or_default();
            row.0 += 1;
            row.1 += exclusive;
        }
        if enabled && self.profile.enabled && generation == self.profile.generation {
            let row = if proc_id != u32::MAX {
                let idx = proc_id as usize;
                if idx >= self.profile.by_id.len() {
                    self.profile.by_id.resize_with(idx + 1, ProcSample::default);
                }
                &mut self.profile.by_id[idx]
            } else {
                self.profile.procs.entry((ty, name)).or_default()
            };
            row.calls += 1;
            row.exclusive += exclusive;
            row.active += active;
            row.elapsed += elapsed;
        }
        result
    }

    pub(crate) fn world_profile(&mut self, args: &[Value]) -> Value {
        let command = args.first().and_then(Value::as_num).unwrap_or_default() as i32;
        let second = args.get(1).map(|v| self.flat(v)).unwrap_or_default();
        let format = args.get(2).filter(|v| !matches!(v, Value::Null)).map(|v| self.flat(v));
        let maps = second.as_ref() == "sendmaps";
        if format.is_some() && !second.is_empty() && !maps { return Value::Null; }
        let json = format.as_deref().unwrap_or(&second) == "json";
        let running = command & 1 == 0;
        let clear = command & 2 != 0;
        let average = command & 4 != 0;
        let mut records = Vec::new();
        let columns: &[&str] = if maps {
            self.profile.maps_enabled = running;
            if clear {
                self.profile.map_calls = 0;
                self.profile.map_ns = 0;
                return Value::Null;
            }
            let calls = self.profile.map_calls;
            if calls > 0 {
                let value = seconds(self.profile.map_ns, calls, average);
                records.push(serde_json::json!({"name":"SendMaps", "unit":"s", "value":value, "calls":calls}));
            }
            &["name", "value", "calls"]
        } else {
            self.profile.enabled = running;
            if clear {
                self.profile.generation += 1;
                self.profile.procs.clear();
                self.profile.by_id.clear();
                return Value::Null;
            }
            let mut merged: HashMap<(NodeIndex, &'static str), ProcSample> = HashMap::default();
            for (&key, row) in &self.profile.procs {
                if row.calls > 0 {
                    merged.insert(key, *row);
                }
            }
            for (id, row) in self.profile.by_id.iter().enumerate() {
                if row.calls == 0 { continue; }
                if let Some(entry) = self.proc_entries.get(id) {
                    let dst = merged.entry((entry.ty, entry.pname)).or_default();
                    dst.calls += row.calls;
                    dst.exclusive += row.exclusive;
                    dst.active += row.active;
                    dst.elapsed += row.elapsed;
                    dst.overhead += row.overhead;
                }
            }
            let mut samples: Vec<_> = merged.iter().collect();
            samples.sort_unstable_by_key(|((ty, name), row)| (std::cmp::Reverse(row.exclusive), ty.index(), *name));
            for (&(ty, name), row) in samples {
                let owner = self.type_path(ty).trim_end_matches('/');
                let declaration = self.ty(ty).procs.get(name).and_then(|p| p.declaration.as_ref());
                let prefix = match declaration.filter(|d| !d.location.is_builtins()).map(|d| d.kind) {
                    Some(ProcDeclKind::Verb) => "/verb",
                    Some(ProcDeclKind::Proc) => "/proc",
                    None if owner.is_empty() => "/proc",
                    None => "",
                };
                let time = |ns| seconds(ns, row.calls, average);
                records.push(serde_json::json!({
                    "name":format!("{owner}{prefix}/{name}"), "self":time(row.exclusive),
                    "total":time(row.active), "real":time(row.elapsed), "over":time(row.overhead), "calls":row.calls
                }));
            }
            &["name", "self", "total", "real", "over", "calls"]
        };
        if json {
            return Value::str(&serde_json::to_string(&records).unwrap());
        }
        let mut list: Vec<_> = columns.iter().map(|s| Value::str(s)).collect();
        for row in records {
            for &column in columns {
                let v = &row[column];
                list.push(if let Some(name) = v.as_str() { Value::str(name) } else { Value::Num(v.as_f64().unwrap() as f32) });
            }
        }
        Value::list(list)
    }
}

fn seconds(ns: u64, calls: u64, average: bool) -> f64 {
    ns as f64 / 1e9 / if average { calls as f64 } else { 1.0 }
}
