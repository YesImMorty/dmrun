use serde_json::json;
use super::native_view::native_flick_icon_slot;
use crate::byond_media::{encode_flick, FlickTarget, FLICK, NULL_SLOT};
use crate::interp::*;
use crate::natives::Flick;
use crate::value::*;

use std::cell::RefCell;
use std::time::{Duration, Instant};

const MID_TICK_VIEW_MIN_INTERVAL_SECS: f32 = 0.2;
const MID_TICK_VIEW_REPEAT_INTERVAL: Duration = Duration::from_secs(1);

thread_local! {
    /// Per-native-connection requested statpanel `mode` byte from `C->S kind=107`,
    /// keyed by the connection's unique UUID `cache_scope` (default `1`).
    static NATIVE_STAT_MODES: RefCell<crate::fast::HashMap<String, u8>> = RefCell::default();
}

pub(crate) struct TickUsageSamples {
    samples: [(f32, f32); 16],
    next: usize,
    partial_work: Duration,
    partial_maps: Duration,
    budget_scale: f32,
    last_view_sent_at: Option<Instant>,
    last_mid_tick_view_tick: u64,
}

impl Default for TickUsageSamples {
    fn default() -> Self {
        Self {
            samples: [(0.0, 0.0); 16],
            next: 0,
            partial_work: Duration::ZERO,
            partial_maps: Duration::ZERO,
            budget_scale: 1.0,
            last_view_sent_at: None,
            last_mid_tick_view_tick: 0,
        }
    }
}

impl TickUsageSamples {
    fn finish(&mut self, work: Duration, maps: Duration, lag: f32) -> (f32, f32) {
        let scale = 1000.0 / (lag * self.budget_scale);
        self.samples[self.next] = (
            (work + std::mem::take(&mut self.partial_work)).as_secs_f32() * scale,
            (maps + std::mem::take(&mut self.partial_maps)).as_secs_f32() * scale,
        );
        self.next = (self.next + 1) % self.samples.len();
        let (cpu, map_cpu) = self.samples.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
        (cpu / 16.0, map_cpu / 16.0)
    }
}

impl Vm {
    /// Does any type define Stat() (BYOND's legacy info panel)?
    pub(super) fn stat_defined(&mut self) -> bool {
        if let Some(b) = self.stat_defined {
            return b;
        }
        let b = self.all_type_indices().any(|t| self.type_has_code_proc(t, "Stat"));
        self.stat_defined = Some(b);
        b
    }

    pub(super) fn set_native_stat_mode(&self, client: ObjId, mode: u8) {
        let Some(scope) = self.clients.get(&client).map(|c| c.cache_scope.clone()) else {
            return;
        };
        NATIVE_STAT_MODES.with(|cell| {
            let mut modes = cell.borrow_mut();
            if modes.len() > self.clients.len().saturating_add(16) {
                modes.retain(|k, _| self.clients.values().any(|c| c.cache_scope == *k));
            }
            modes.insert(scope, mode);
        });
    }

    fn native_stat_mode(&self, client: ObjId) -> u8 {
        let Some(scope) = self.clients.get(&client).map(|c| c.cache_scope.as_str()) else {
            return 1;
        };
        NATIVE_STAT_MODES.with(|cell| cell.borrow().get(scope).copied().unwrap_or(1))
    }

    /// The client whose Stat() is running.
    pub fn stat_client(&self) -> Option<ObjId> {
        self.stat_for
    }

    /// Run one client's Stat() and send its panels if they changed.
    pub(super) fn refresh_stat(&mut self, client: ObjId) {
        let Some(mut panels) = self.run_stat(client) else { return };
        let (moved, mut active) = self.follow_stat_panels(client, &panels);
        if moved {
            let Some(again) = self.run_stat(client) else { return };
            active = self.follow_stat_panels(client, &again).1;
            panels = again;
        }
        if self.clients.get(&client).is_some_and(|c| c.native.is_some()) {
            let tabs: Vec<String> = panels.iter().map(|(n, _)| n.clone()).collect();
            let active_idx = tabs
                .iter()
                .position(|t| *t == active)
                .unwrap_or(0)
                .min(u16::MAX as usize) as u16;
            let active_lines = panels
                .get(active_idx as usize)
                .map(|(_, lines)| lines.as_slice())
                .unwrap_or(&[]);
            let nv = self.clients[&client].native.as_ref().unwrap();
            let rows: Vec<crate::byond_media::StatRow> = active_lines
                .iter()
                .take(u16::MAX as usize)
                .enumerate()
                .map(|(i, line)| {
                    let label = line.get(0).and_then(|v| v.as_str()).unwrap_or("").to_owned();
                    let text = line.get(1).and_then(|v| v.as_str()).unwrap_or("").to_owned();
                    let value = if let Some(obj) = line.get(2).and_then(|v| v.as_u64()) {
                        if let Some((kind, id, serial, app_id)) = nv.movable_stat_info(ObjId(obj as u32)) {
                            crate::byond_media::StatValue::Atom {
                                kind,
                                id,
                                serial,
                                app_id,
                            }
                        } else {
                            crate::byond_media::StatValue::Text(text)
                        }
                    } else {
                        crate::byond_media::StatValue::Text(text)
                    };
                    crate::byond_media::StatRow {
                        label,
                        value,
                        index: i as u16,
                    }
                })
                .collect();
            let mode = self.native_stat_mode(client);
            let nv = self.clients.get_mut(&client).unwrap().native.as_mut().unwrap();
            if !(tabs.is_empty() && nv.last_native_stat.is_empty()) {
                let bytes = crate::byond_media::encode_statpanels_with_mode(&tabs, active_idx, &rows, mode);
                if nv.last_native_stat != bytes {
                    nv.last_native_stat = bytes.clone();
                    self.clients[&client]
                        .out
                        .send_native(crate::byond_media::STATPANELS, bytes);
                }
            }
            if crate::replay_visual::recording() && crate::replay_visual::include_statpanel_enabled() && !panels.is_empty() {
                let bare = Self::bare_panel_label(panels.iter().map(|(n, _)| n));
                if let Some((name, _)) = panels.iter_mut().find(|(n, _)| n.is_empty()) {
                    *name = bare.to_string();
                    if active.is_empty() {
                        active = bare.to_string();
                    }
                }
                crate::replay_visual::record_stat_panels(Some(&active), panels);
            }
            return;
        }
        let bare = Self::bare_panel_label(panels.iter().map(|(n, _)| n));
        if let Some((name, _)) = panels.iter_mut().find(|(n, _)| n.is_empty()) {
            *name = bare.to_string();
            if active.is_empty() {
                active = bare.to_string();
            }
        }
        if crate::replay_visual::recording() && crate::replay_visual::include_statpanel_enabled() && !panels.is_empty() {
            crate::replay_visual::record_stat_panels(Some(&active), panels.clone());
        }
        let msg = json!({ "t": "statpanels", "active": active, "panels": panels.iter().map(|(n, l)| json!({ "name": n, "lines": l })).collect::<Vec<_>>() }).to_string();
        let ids: crate::fast::HashSet<ObjId> = panels.iter().flat_map(|(_, l)| l.iter()).filter_map(|line| line.get(2).and_then(|v| v.as_u64())).map(|i| ObjId(i as u32)).collect();
        if let Some(c) = self.clients.get_mut(&client) {
            c.stat_ids = ids;
            if c.last_stat != msg {
                c.last_stat = msg.clone();
                let _ = c.out.send(msg);
            }
        }
    }

    /// Call the client's Stat() and return the panels it filled.
    fn run_stat(&mut self, client: ObjId) -> Option<Vec<(String, Vec<serde_json::Value>)>> {
        self.stat_collect = Some((String::new(), Vec::new()));
        self.stat_for = Some(client);
        let mob = self.client_mob(client).map(Value::Ref).unwrap_or(Value::Null);
        self.top_level(move |vm| vm.call_proc(Value::Ref(client), "Stat", Vec::new(), mob));
        self.stat_for = None;
        self.stat_collect.take().map(|(_, panels)| panels)
    }

    /// When the set of panels changed without the open one in it, open the first.
    /// Returns `(moved, open)`: `moved` is true if `client.statpanel` changed
    /// (BYOND then calls Stat() once more), and `open` is the resulting panel name.
    fn follow_stat_panels(&mut self, client: ObjId, panels: &[(String, Vec<serde_json::Value>)]) -> (bool, String) {
        let open = self.open_stat_panel(client);
        let Some(conn) = self.clients.get_mut(&client) else { return (false, open) };
        if conn.stat_tabs.iter().eq(panels.iter().map(|(n, _)| n)) {
            return (false, open);
        }
        conn.stat_tabs = panels.iter().map(|(n, _)| n.clone()).collect();
        if panels.iter().any(|(n, _)| *n == open) {
            return (false, open);
        }
        let first = panels.first().map_or("", |(n, _)| n.as_str());
        self.select_stat_panel(client, first);
        let moved = first != open;
        (moved, first.to_owned())
    }

    /// Zero-allocation check whether `client.statpanel` matches `want` (null as `""`).
    #[inline]
    pub(crate) fn is_open_stat_panel(&self, client: ObjId, want: &str) -> bool {
        match self.obj(client).and_then(|o| o.vars.get_sym(crate::interp::sym::STATPANEL)) {
            Some(v) => self.flat(v).as_ref() == want,
            None => want.is_empty(),
        }
    }

    /// client.statpanel as text, "" when null.
    pub(crate) fn open_stat_panel(&self, client: ObjId) -> String {
        self.obj(client).and_then(|o| o.vars.get_sym(crate::interp::sym::STATPANEL)).map(|v| self.flat(v).to_string()).unwrap_or_default()
    }

    pub(crate) fn select_stat_panel(&mut self, client: ObjId, name: &str) {
        let value = if name.is_empty() { Value::Null } else { Value::str(name) };
        if let Some(o) = self.obj_mut(client) {
            o.vars.insert_sym(crate::interp::sym::STATPANEL, value);
        }
    }

    /// The tab label of the unnamed panel, unless the game has a "Stats" of its own.
    pub(crate) fn bare_panel_label<'a>(mut panels: impl Iterator<Item = &'a String>) -> &'static str {
        if panels.any(|n| n == "Stats") { "" } else { "Stats" }
    }

    /// Does the game define world/Tick()? (Cached: checked every tick.)
    fn world_tick_defined(&mut self) -> bool {
        if let Some(b) = self.world_tick_cache {
            return b;
        }
        let b = self
            .find_type("/world")
            .is_some_and(|w| self.type_has_code_proc(w, "Tick"));
        self.world_tick_cache = Some(b);
        b
    }

    /// world.tick_lag in deciseconds (world.fps = 10 / tick_lag).
    pub fn tick_lag(&self) -> f32 {
        match self.obj(self.world).and_then(|w| w.vars.get_sym(crate::interp::sym::TICK_LAG)) {
            Some(Value::Num(n)) if *n > 0.0 => n.clamp(0.01, 100.0),
            _ => 1.0,
        }
    }

    /// Scale factor applied to the tick budget when reporting `world.tick_usage`
    /// and `world.cpu`. Defaults to `1.0`. Raised temporarily during automatic
    /// empty-world fast-init bursts without changing `world.time` or `tick_lag`.
    pub fn set_fast_init_tick_budget_scale(&mut self, scale: f32) {
        self.tick_usage_samples.budget_scale =
            if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    }

    #[inline]
    pub fn fast_init_tick_budget_scale(&self) -> f32 {
        self.tick_usage_samples.budget_scale
    }

    /// Headroom (in seconds) reserved at the end of a tick for `send_views()`
    /// when clients are connected and not in fast-init burst mode.
    #[inline]
    pub(crate) fn map_reserve_secs(&self) -> f32 {
        if self.clients.is_empty() || self.fast_init_tick_budget_scale() > 1.0 {
            return 0.0;
        }
        (self.avg_map_ms * 1.15 + 3.0) * 0.001
    }

    /// Adaptive inter-task scheduler slice budget. Reserves `map_reserve_secs()`
    /// for view fanout when clients are connected and not in fast-init mode,
    /// clamped to `[55%, 85%]` of the tick budget.
    #[inline]
    pub(crate) fn scheduler_slice_budget(&self) -> Duration {
        let tick_budget = self.tick_lag() * 0.1 * self.fast_init_tick_budget_scale();
        let budget_secs = if self.clients.is_empty() || self.fast_init_tick_budget_scale() > 1.0 {
            tick_budget * 0.85
        } else {
            (tick_budget - self.map_reserve_secs()).clamp(tick_budget * 0.55, tick_budget * 0.85)
        };
        Duration::from_secs_f32(budget_secs.max(0.01))
    }

    #[inline]
    pub(crate) fn record_map_duration(&mut self, maps: Duration) {
        if self.clients.is_empty() {
            self.avg_map_ms = 0.0;
            return;
        }
        let map_ms = maps.as_secs_f32() * 1000.0;
        self.avg_map_ms = if self.avg_map_ms == 0.0 {
            map_ms
        } else if map_ms > self.avg_map_ms {
            // Fast rise so sudden crowd/fanout spikes reserve headroom quickly.
            self.avg_map_ms * 0.65 + map_ms * 0.35
        } else {
            // Gentle decay so budget remains stable between bursty ticks.
            self.avg_map_ms * 0.92 + map_ms * 0.08
        };
    }

    /// Mid-tick scheduler/world-Tick yields return to the host loop to service
    /// I/O while continuing the *same* DM tick (`world.time` has not advanced).
    /// Pace `send_views()` on those continuation slices so heavy round-start
    /// bursts do not re-render and re-send partial frames on every slice.
    fn maybe_send_mid_tick_views(&mut self) -> Duration {
        if self.clients.is_empty() {
            return Duration::ZERO;
        }
        let now = Instant::now();
        let min_interval = if self.tick_usage_samples.last_mid_tick_view_tick == self.tick_count {
            MID_TICK_VIEW_REPEAT_INTERVAL
        } else {
            Duration::from_secs_f32((self.clock_tick_lag * 0.2).max(MID_TICK_VIEW_MIN_INTERVAL_SECS))
        };
        if self
            .tick_usage_samples
            .last_view_sent_at
            .is_some_and(|last| now.saturating_duration_since(last) < min_interval)
        {
            return Duration::ZERO;
        }
        let start = Instant::now();
        self.send_views();
        let maps = start.elapsed();
        self.tick_usage_samples.last_view_sent_at = Some(Instant::now());
        self.tick_usage_samples.last_mid_tick_view_tick = self.tick_count;
        maps
    }

    pub fn tick(&mut self) -> Duration {
        let prof = !self.standby_mode && crate::profiler::vm_hook_active();
        let vm_start = if prof {
            crate::profiler::on_vm_tick_begin(self);
            Some(Instant::now())
        } else {
            None
        };
        // Session IDs are never reused. Drop replies and dynamic skin controls
        // for closed sessions before resuming tasks that were waiting on them.
        if !self.wingets.is_empty() {
            self.wingets.retain(|_, (client, _)| self.clients.contains_key(client));
        }
        if !self.ext.client_controls.is_empty() {
            self.ext.client_controls.retain(|client, _| self.clients.contains_key(client));
        }
        if !self.continuing_pass() {
            self.tick_count += 1;
            self.clock_tick_lag = self.tick_lag();
            if !self.standby_mode && self.tick_count % 20 == 0 {
                crate::interp::reload_trace_file();
                self.eval_debug_file();
            }
            self.budget = 0;
            // walk*() steps come before sleeping procs resume (as in BYOND).
            self.run_walks();
        }
        if !self.run_scheduler() {
            let start = Instant::now();
            let maps = self.maybe_send_mid_tick_views();
            let work = self.tick_start.elapsed();
            if let Some(vm_start) = vm_start {
                let vm_dur = start.saturating_duration_since(vm_start);
                crate::profiler::on_vm_tick_end(self, vm_dur, maps, work);
            }
            self.tick_usage_samples.partial_work += work;
            self.tick_usage_samples.partial_maps += maps;
            return maps; // service host I/O before continuing the same DM tick
        }
        // world/Tick(): after sleeping procs and queued commands, before maps go out.
        if self.world_tick_ran_tick != self.tick_count && self.world_tick_defined() {
            self.world_tick_ran_tick = self.tick_count;
            let world = Value::Ref(self.world);
            if !self.run_world_tick_proc(world) {
                let start = Instant::now();
                let maps = self.maybe_send_mid_tick_views();
                let work = self.tick_start.elapsed();
                if let Some(vm_start) = vm_start {
                    let vm_dur = start.saturating_duration_since(vm_start);
                    crate::profiler::on_vm_tick_end(self, vm_dur, maps, work);
                }
                self.tick_usage_samples.partial_work += work;
                self.tick_usage_samples.partial_maps += maps;
                return maps; // service host I/O before continuing the same DM tick
            }
        }
        // Drain any GC backlog deferred by earlier budgeted ticks even on idle ticks.
        if !self.gc_heap.is_empty() {
            if let Err(e) = self.collect_garbage_for_tick() {
                self.report(&e);
            }
        }
        // Reclaim dead unreferenced interned appearances once the cache crosses its high-water mark.
        if self.appearance_cache.len() >= self.appearance_cache_sweep_at {
            if self.maybe_sweep_appearance_cache() > 0 && self.has_runnable_gc() {
                if let Err(e) = self.collect_garbage_for_tick() {
                    self.report(&e);
                }
            }
        }
        let frame_time = self.time;
        self.time += self.clock_tick_lag;
        self.clock_tick += 1;
        let _ = self.flush_savefiles(false);
        // Legacy info panels: Stat() about once a second.
        let per_second = (10.0 / self.tick_lag()).round().max(1.0) as u64;
        if !self.clients.is_empty() && self.stat_defined() {
            // Preserve each client's cadence without running every Stat() on the same tick.
            let phase = self.tick_count % per_second;
            let ids: smallvec::SmallVec<[ObjId; 16]> = self.clients.keys().copied().filter(|id| u64::from(id.0) % per_second == phase).collect();
            for c in ids {
                if self.clients.get(&c).is_some_and(|cl| {
                    cl.native.as_ref().is_some_and(|n| n.has_view())
                        && cl.out.queued_native_views() >= crate::world::view::MAX_UNSENT_VIEWS
                }) {
                    continue;
                }
                self.refresh_stat(c);
            }
        }
        // The server clock, for client-side animate() playback; finished
        // animations are forgotten promptly each tick so expired tracks do not
        // linger in appearance/PVS caches or accumulate across ticks.
        if !self.ext.animations.is_empty() {
            let now = frame_time;
            self.ext.animations.retain(|_, tracks| {
                if !tracks.iter().all(|t| t.running(now)) { tracks.retain(|t| t.running(now)); }
                !tracks.is_empty()
            });
        }
        if !self.ext.chains.is_empty() {
            let animations = &self.ext.animations;
            self.ext.chains.retain(|id, chains| {
                crate::natives::sweep_chains(chains, frame_time);
                !chains.is_empty() || animations.contains_key(id)
            });
        }
        if self.tick_count % 20 == 1 && self.clients.values().any(|c| !c.out.is_native()) {
            let clock: std::sync::Arc<str> = json!({ "t": "clock", "wt": frame_time, "tl": self.tick_lag() }).to_string().into();
            for c in self.clients.values() {
                if !c.out.is_native() {
                    c.out.broadcast_event(&clock);
                }
            }
        }
        self.refresh_verbs();
        let map_start = Instant::now();
        let vm_dur = vm_start.map(|s| map_start.saturating_duration_since(s));
        // Render the tick just executed. At the next tick's time a one-tick
        // animation would expire before its first frame reached a browser.
        self.caches.view_time = Some(frame_time);
        self.send_views();
        self.caches.view_time = None;
        if !self.clients.is_empty() {
            self.tick_usage_samples.last_view_sent_at = Some(Instant::now());
        }
        for (id, flick) in std::mem::take(&mut self.ext.flicks) {
            if crate::replay_visual::recording(){
                let v=match &flick{
                    Flick::State{state,icon}=>json!({"id":id.0,"kind":"state","value":state,"icon":icon,"vis":"public"}),
                    Flick::Icon(path)=>json!({"id":id.0,"kind":"icon","value":path,"vis":"public"})
                };
                crate::replay_visual::event("flicks",v);
            }
            let mut ws_msg: Option<std::sync::Arc<str>> = None;
            let obj = self.obj(id);
            let is_movable = obj.is_some_and(|o| o.kind.is_movable());
            let atom_kind = if obj.is_some_and(|o| o.kind == Kind::Mob) { 0 } else { 2 };
            for client in self.clients.values() {
                if !client.native.as_ref().map_or_else(|| client.snapshot_contains(id), |native| native.shows(id)) {
                    continue;
                }
                if let Some(native) = &client.native {
                    if !is_movable
                        || (native.has_view()
                            && client.out.queued_native_views() >= crate::world::view::MAX_UNSENT_VIEWS)
                    {
                        continue;
                    }
                    let Some((atom_id, serial)) = native.wire_ref(id) else {
                        continue;
                    };
                    let slot = |path| native_flick_icon_slot(
                        self.ext.native_resources.as_deref(), &client.out, &self.rsc_root, path,
                    );
                    let target = match &flick {
                        Flick::State { state, icon } => FlickTarget::State {
                            state: state.clone(),
                            atom_kind,
                            atom_id,
                            icon_slot: icon.as_deref().and_then(slot).unwrap_or(NULL_SLOT),
                            serial,
                        },
                        Flick::Icon(path) => {
                            let Some(icon_slot) = slot(path) else { continue };
                            FlickTarget::Icon { icon_slot, atom_kind, atom_id, serial }
                        }
                    };
                    client.out.send_native(FLICK, encode_flick(&target));
                } else {
                    let msg = ws_msg.get_or_insert_with(|| {
                        match &flick {
                            Flick::State { state, icon } => json!({"t": "flick", "id": id.0, "kind": "state", "value": state, "icon": icon}),
                            Flick::Icon(path) => json!({"t": "flick", "id": id.0, "kind": "icon", "value": path}),
                        }.to_string().into()
                    });
                    client.out.broadcast_event(msg);
                }
            }
        }
        let maps = map_start.elapsed();
        self.record_map_duration(maps);
        if self.profile.maps_enabled {
            self.profile.map_calls += 1;
            self.profile.map_ns += maps.as_nanos() as u64;
        }
        let work = self.tick_start.elapsed();
        if let Some(vm_dur) = vm_dur {
            crate::profiler::on_vm_tick_end(self, vm_dur, maps, work);
        }
        let (cpu, map_cpu) = self.tick_usage_samples.finish(work, maps, self.tick_lag());
        let world = self.obj_mut(self.world).unwrap();
        world.vars.insert_sym(sym::CPU, Value::Num(cpu));
        world.vars.insert_sym(sym::MAP_CPU, Value::Num(map_cpu));
        let tick_ms = work.as_secs_f32() * 1000.0;
        self.last_tick_ms = tick_ms;
        self.avg_tick_ms = if self.avg_tick_ms == 0.0 { tick_ms } else { self.avg_tick_ms * 0.85 + tick_ms * 0.15 };
        if self.tick_count % per_second == 0 && self.clients.values().any(|c| !c.out.is_native()) {
            let stats: std::sync::Arc<str> = self.server_stats_json().to_string().into();
            for client in self.clients.values() {
                if !client.out.is_native() {
                    client.out.broadcast_event(&stats);
                }
            }
        }
        if crate::replay::tick_hook_active() {
            crate::replay::on_tick_end(self);
        }
        maps
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::net::{self, NetEvent};
    use std::net::{TcpListener, TcpStream};
    use std::os::fd::AsRawFd;
    use std::sync::{atomic::AtomicU64, mpsc, Arc};
    use std::time::{Duration, Instant};
    use tungstenite::WebSocket;

    fn set_receive_buffer(stream: &TcpStream, bytes: libc::c_int) {
        let result = unsafe {
            libc::setsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVBUF,
                (&bytes as *const libc::c_int).cast(),
                std::mem::size_of_val(&bytes) as libc::socklen_t,
            )
        };
        assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
    }

    fn read_view(ws: &mut WebSocket<TcpStream>) -> serde_json::Value {
        loop {
            let text = ws.read().unwrap().into_text().unwrap();
            let message: serde_json::Value = serde_json::from_str(&text).unwrap();
            if matches!(message["t"].as_str(), Some("view" | "view_delta")) {
                return message;
            }
        }
    }

    #[test]
    fn tick_announces_a_generated_flick_icon_before_using_each_clients_slot() {
        use crate::byond_media::decode_flick;
        use crate::byond_native::browser_resource::{Catalog, Event};
        use crate::icons::{encode_dmi, Icon, Sprite, GENERATED_DIR};
        use crate::net::{Login, WsOut, WsPayload};
        use std::sync::Mutex;

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("equipment.dmi"), include_bytes!("../../../tests/native/equipment.dmi")).unwrap();
        let dme = dir.path().join("flick.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
/obj/icon = 'equipment.dmi'
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        let resources = crate::byond_resources::Resources::load(
            dir.path(), vec!["equipment.dmi".into()], &dir.path().join("flick.rsc"), false,
        ).unwrap();
        vm.ext.native_resources = Some(resources.into());
        vm.boot(&[]).unwrap();
        let atom = vm.instantiate(vm.find_type("/obj").unwrap()).unwrap();
        vm.relocate(atom, vm.grid.get(&(2, 2, 1)).copied());

        let mut sprite = Sprite::empty(2, 2);
        sprite.frames = 2;
        sprite.images.push(sprite.images[0].clone());
        let bytes = encode_dmi(&Icon { w: 2, h: 2, states: vec![(String::new(), sprite)] }).unwrap();
        let digest = crate::natives::hash("md5", &bytes).unwrap();
        let path = format!("{GENERATED_DIR}/icon-{digest}.dmi");
        assert!(vm.ext.native_resources.as_ref().unwrap().slot(&path).is_none());
        std::fs::create_dir_all(dir.path().join(GENERATED_DIR)).unwrap();
        std::fs::write(dir.path().join(&path), &bytes).unwrap();
        let icon = vm.instantiate(vm.find_type("/icon").unwrap()).unwrap();
        vm.icon_init(icon, &[Value::cached_resource(path)]).unwrap();

        let mut clients = Vec::new();
        for (key, slot) in [("First", 7), ("Second", 21)] {
            let (tx, rx) = mpsc::channel();
            let out = WsOut::with_native_catalog(tx, Arc::new(Mutex::new(Catalog::new(slot))));
            let login = Login { key: key.into(), locale: "en".into(), token: "".into(), cid: "".into(), address: "127.0.0.1".into(), view_delta: false };
            let client = vm.connect(&login, out);
            clients.push((client, slot, rx));
        }

        let mut frame = Frame::new(Value::Null, Value::Null);
        for _ in 0..2 {
            vm.call_global_pub(&mut frame, "flick", vec![(None, Value::Ref(icon)), (None, Value::Ref(atom))]).unwrap();
            vm.tick();
        }
        let mut announcement = crate::byond_resources::update_content_id(u32::MAX, &bytes).to_le_bytes().to_vec();
        announcement.push(crate::byond_resources::RESOURCE_ICON);
        for (client, slot, rx) in clients {
            assert!(vm.view_contains(client, atom));
            let wire = vm.clients[&client].native.as_ref().unwrap().wire_id(atom).unwrap();
            let mut messages = rx.try_iter().filter(|msg| matches!(msg, WsPayload::BrowserResource(_) | WsPayload::Native(FLICK, _)));
            let Some(WsPayload::BrowserResource(Event::Announced(frames))) = messages.next() else {
                panic!("expected a generated icon announcement before flick");
            };
            assert_eq!(frames, [(14, announcement.clone())]);
            for _ in 0..2 {
                let Some(WsPayload::Native(FLICK, body)) = messages.next() else { panic!("expected a flick packet") };
                assert_eq!(decode_flick(&body), Some(FlickTarget::Icon {
                    icon_slot: slot,
                    atom_kind: 2,
                    atom_id: wire,
                    serial: 1,
                }));
            }
            assert!(messages.next().is_none());
        }
    }

    #[test]
    fn slow_client_gets_a_full_view_on_the_next_tick_then_resumes_deltas() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("slow-view.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
    fps = 100
/turf
    name = "floor"
    mouse_opacity = 2
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let tile = *vm.grid.get(&(2, 2, 1)).unwrap();
        let rename = |vm: &mut Vm, name: &str| {
            vm.set_var(&Value::Ref(tile), "name", Value::str(name)).unwrap();
        };

        let (events, received) = mpsc::channel();
        let addr = (0..5).find_map(|_| {
            let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1))).ok().map(|_| addr)
        }).expect("could not bind a loopback WebSocket listener");
        let timeout = Duration::from_secs(4);
        let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        // Keep the real writer stalled on a large FIFO event while DM ticks.
        set_receive_buffer(&stream, 16 * 1024);
        let (mut ws, _) = tungstenite::client(format!("ws://{addr}/?key=SlowView&view=delta"), stream).unwrap();
        let NetEvent::Connect { login, out, .. } = received.recv_timeout(timeout).unwrap() else {
            panic!("expected the WebSocket login");
        };
        assert!(login.view_delta);
        vm.connect(&login, out.clone());
        vm.tick();
        let full = read_view(&mut ws);
        assert_eq!(full["t"], "view");

        rename(&mut vm, "first delta");
        vm.tick();
        assert_eq!(read_view(&mut ws)["t"], "view_delta");

        let mut barrier = String::with_capacity(3_900_000);
        barrier.push_str(r#"{"t":"chat","text":""#);
        barrier.extend(std::iter::repeat_n('x', 3_800_000));
        barrier.push_str("\"}");
        out.send(barrier.clone()).unwrap();
        let mut byte = [0];
        assert_eq!(ws.get_ref().peek(&mut byte).unwrap(), 1);
        for frame in 0..50 {
            if frame==6{
                assert!(out.pending_views()<6,"slow client must coalesce before overflow");
                assert!(!out.waiting_for_full());
            }
            rename(&mut vm, &format!("queued floor {frame}"));
            vm.tick();
        }
        assert!(out.telemetry().dropped_stale_views > 0);
        set_receive_buffer(ws.get_ref(), 1024 * 1024);
        assert_eq!(ws.read().unwrap().into_text().unwrap().as_str(), barrier);

        let deadline = Instant::now() + timeout;
        while out.telemetry().queued_bytes != 0 {
            assert!(Instant::now() < deadline, "the view transport did not drain");
            std::thread::sleep(Duration::from_millis(1));
        }

        // Leave the world unchanged so a fresh full view must come from resync.
        vm.tick();
        let full = read_view(&mut ws);
        assert_eq!(full["t"], "view");
        let row = full["atoms"].as_array().unwrap().iter().find(|row| row[0] == tile.0).unwrap();
        assert_eq!(row[4], "queued floor 49");

        rename(&mut vm, "after resync");
        vm.tick();
        let delta = read_view(&mut ws);
        assert_eq!(delta["t"], "view_delta");
        assert_eq!(delta["atoms"].as_array().unwrap().len(), 1);
        assert_eq!(delta["atoms"][0][0], tile.0);
        assert_eq!(delta["atoms"][0][4], "after resync");
        let order: Vec<_> = full["atoms"].as_array().unwrap().iter().map(|row| row[0].clone()).collect();
        assert_eq!(delta["atom_order"], json!(order));
    }
}

#[cfg(test)]
mod adaptive_budget_tests {
    use super::*;

    #[test]
    fn adaptive_slice_budget_gc_slack_and_tick_usage_reserve_map_headroom() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("adaptive_budget.dme");
        std::fs::write(&dme, "/world\n    fps = 20\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();
        let world = Value::Ref(vm.world);

        // 1. With no clients connected: 85% slice budget (42.5ms at 20 FPS), 0 map reserve,
        // and record_map_duration keeps avg_map_ms at 0.
        vm.record_map_duration(Duration::from_millis(15));
        assert_eq!(vm.avg_map_ms, 0.0);
        assert_eq!(vm.map_reserve_secs(), 0.0);
        assert!((vm.scheduler_slice_budget().as_secs_f32() - 0.0425).abs() < 1e-4);

        // 2. Connect a client -> EWMA tracks map duration with fast rise & gentle decay.
        let login = crate::net::Login {
            key: "BudgetTester".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "1".into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let _client = vm.connect(&login, crate::net::WsOut::test_browser_ext2());
        vm.record_map_duration(Duration::from_millis(10));
        assert!((vm.avg_map_ms - 10.0).abs() < 1e-3);
        vm.record_map_duration(Duration::from_millis(20));
        assert!((vm.avg_map_ms - (10.0 * 0.65 + 20.0 * 0.35)).abs() < 1e-3);
        let after_rise = vm.avg_map_ms;
        vm.record_map_duration(Duration::from_millis(5));
        assert!((vm.avg_map_ms - (after_rise * 0.92 + 5.0 * 0.08)).abs() < 1e-3);

        // 3. Adaptive slice_budget clamps to [55%, 85%] of 50ms (= [27.5ms, 42.5ms]).
        vm.avg_map_ms = 12.0;
        // reserve = 12 * 1.15 + 3 = 16.8ms -> 50 - 16.8 = 33.2ms
        assert!((vm.scheduler_slice_budget().as_secs_f32() - 0.0332).abs() < 1e-4);
        vm.avg_map_ms = 40.0;
        assert!((vm.scheduler_slice_budget().as_secs_f32() - 0.0275).abs() < 1e-4);
        vm.avg_map_ms = 0.0;
        assert!((vm.scheduler_slice_budget().as_secs_f32() - 0.0425).abs() < 1e-4);

        // 4. Fast-init burst disables map reserve cleanly.
        vm.avg_map_ms = 20.0;
        vm.set_fast_init_tick_budget_scale(4.0);
        assert_eq!(vm.map_reserve_secs(), 0.0);
        assert!((vm.scheduler_slice_budget().as_secs_f32() - 0.17).abs() < 1e-3);
        vm.set_fast_init_tick_budget_scale(1.0);

        // 5. Remaining-slack GC budget clamps cleanly to [1ms, 8ms].
        vm.avg_map_ms = 12.0; // target = 33.2ms
        vm.tick_start = Instant::now();
        assert_eq!(vm.gc_tick_budget(), crate::gc::GC_TICK_BUDGET);
        vm.tick_start = Instant::now() - Duration::from_millis(30);
        let mid_budget = vm.gc_tick_budget();
        assert!(
            mid_budget > crate::gc::GC_MIN_SLACK_BUDGET && mid_budget < crate::gc::GC_TICK_BUDGET,
            "expected slack budget between 1ms and 8ms, got {mid_budget:?}"
        );
        vm.tick_start = Instant::now() - Duration::from_millis(45);
        assert_eq!(vm.gc_tick_budget(), crate::gc::GC_MIN_SLACK_BUDGET);

        // 6. world.tick_usage reports real elapsed percentage of tick_lag (without
        // double-deducting avg_map_ms on top of DM MCs that already subtract world.map_cpu).
        vm.avg_map_ms = 1.5;
        vm.tick_start = Instant::now() - Duration::from_millis(25);
        let low_map = vm.get_var(&world, "tick_usage").unwrap().as_num().unwrap();
        vm.avg_map_ms = 12.0;
        vm.tick_start = Instant::now() - Duration::from_millis(25);
        let high_map = vm.get_var(&world, "tick_usage").unwrap().as_num().unwrap();
        assert!(
            low_map >= 48.0 && low_map <= 65.0 && (high_map - low_map).abs() < 10.0,
            "expected world.tick_usage to stay based on real 50ms tick: low_map={low_map} high_map={high_map}"
        );
    }

    #[test]
    fn native_statpanels_keeps_unnamed_panel_raw_and_is_open_stat_panel_matches() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("native_stat.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1
/client/Stat()
    stat("bare", 1)
    if(statpanel("Gear"))
        stat("item", "wrench")
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();

        let (ntx, nrx) = std::sync::mpsc::channel();
        let native_client = vm.connect(
            &crate::net::Login {
                key: "NativeStat".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_native_channel(ntx),
        );
        nrx.try_iter().for_each(drop);
        vm.refresh_stat(native_client);
        assert!(vm.is_open_stat_panel(native_client, ""));
        assert!(!vm.is_open_stat_panel(native_client, "Gear"));
        let packet = nrx
            .try_iter()
            .find_map(|p| match p {
                crate::net::WsPayload::Native(crate::byond_media::STATPANELS, bytes) => Some(bytes),
                _ => None,
            })
            .expect("expected native STATPANELS packet");
        let expected = crate::byond_media::encode_statpanels(
            &[String::new(), "Gear".to_string()],
            0,
            &[crate::byond_media::StatRow {
                label: "bare".to_string(),
                value: crate::byond_media::StatValue::Text("1".to_string()),
                index: 0,
            }],
        );
        assert_eq!(packet, expected);

        let (wtx, wrx) = std::sync::mpsc::channel();
        let web_client = vm.connect(
            &crate::net::Login {
                key: "WebStat".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(wtx),
        );
        wrx.try_iter().for_each(drop);
        vm.refresh_stat(web_client);
        let msg = wrx
            .try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .find(|m| m["t"] == "statpanels")
            .expect("expected web statpanels json");
        assert_eq!(msg["active"], "Stats");
        assert_eq!(msg["panels"][0]["name"], "Stats");
        assert_eq!(msg["panels"][1]["name"], "Gear");
    }

    #[test]
    fn mid_tick_scheduler_yield_skips_redundant_send_views_within_same_tick() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("mid_tick_yield.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
    fps = 20
/turf
    name = "floor"
    mouse_opacity = 2
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let _client = vm.connect(
            &crate::net::Login {
                key: "YieldWatcher".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx),
        );
        // Complete one normal tick so the initial view is delivered and last_view_sent_at is stamped.
        vm.tick_start = Instant::now();
        vm.tick();
        let count_views = |rx: &std::sync::mpsc::Receiver<String>| {
            rx.try_iter()
                .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .filter(|m| matches!(m["t"].as_str(), Some("view" | "view_delta")))
                .count()
        };
        assert_eq!(count_views(&rx), 1);

        // Schedule a task that mutates the visible turf and hits sleep(-1) across 4 slices.
        let tile = *vm.grid.get(&(2, 2, 1)).unwrap();
        vm.top_level(move |vm| {
            vm.sleep_task(0.0);
            for i in 1..=4 {
                vm.set_var(&Value::Ref(tile), "name", Value::str(&format!("slice-{i}")))?;
                vm.global_sleep("sleep", &[Value::Num(-1.0)])?;
            }
            vm.set_var(&Value::Ref(tile), "name", Value::str("final"))?;
            Ok(Value::Null)
        });

        // Slices 1..=2 yield within the same DM tick right after the previous end-of-tick view:
        // mid-tick send_views() must be skipped on both slices.
        for _ in 0..2 {
            vm.tick_start = Instant::now() - Duration::from_secs(1);
            let maps = vm.tick();
            assert!(vm.continuing_pass());
            assert_eq!(maps, Duration::ZERO);
            assert_eq!(count_views(&rx), 0);
        }

        // Once enough wall time elapses (>200ms) on a stalled tick, Slice 3 sends ONE mid-tick
        // progress view, and Slice 4 immediately afterward skips again until the 1s repeat window.
        vm.tick_usage_samples.last_view_sent_at =
            Some(Instant::now() - Duration::from_millis(250));
        vm.tick_start = Instant::now() - Duration::from_secs(1);
        vm.tick();
        assert!(vm.continuing_pass());
        assert_eq!(count_views(&rx), 1);

        vm.tick_start = Instant::now() - Duration::from_secs(1);
        let maps = vm.tick();
        assert!(vm.continuing_pass());
        assert_eq!(maps, Duration::ZERO);
        assert_eq!(count_views(&rx), 0);

        // Final slice finishes the tick and delivers the authoritative end-of-tick view.
        vm.tick_start = Instant::now();
        vm.tick();
        assert!(!vm.continuing_pass());
        assert_eq!(count_views(&rx), 1);
    }

    #[test]
    fn tick_skips_browser_clock_and_stats_for_native_clients_and_echoes_stat_mode() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("native_tick_filter.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1
    fps = 10
/client/Stat()
    if(statpanel("Status"))
        stat("HP", 100)
    if(statpanel("Gear"))
        stat("Item", "Wrench")
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();

        let (ntx, nrx) = std::sync::mpsc::channel();
        let native_client = vm.connect(
            &crate::net::Login {
                key: "NativeOnly".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_native_channel(ntx),
        );
        let (btx, brx) = std::sync::mpsc::channel();
        let _browser_client = vm.connect(
            &crate::net::Login {
                key: "BrowserOnly".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(btx),
        );
        nrx.try_iter().for_each(drop);
        brx.try_iter().for_each(drop);

        // Run 20 ticks (covers tick_count % 20 == 1 clock and tick_count % per_second == 0 stats).
        for _ in 0..20 {
            vm.tick_start = Instant::now();
            vm.tick();
        }
        let native_json_types: Vec<String> = nrx
            .try_iter()
            .filter_map(|p| match p {
                crate::net::WsPayload::Json(raw) => serde_json::from_str::<serde_json::Value>(&raw)
                    .ok()
                    .and_then(|v| v["t"].as_str().map(str::to_owned)),
                _ => None,
            })
            .collect();
        assert!(
            !native_json_types.iter().any(|t| t == "clock" || t == "stats"),
            "native client must not receive browser-only clock/stats JSON: {native_json_types:?}"
        );
        let browser_json_types: Vec<String> = brx
            .try_iter()
            .filter_map(|raw| {
                serde_json::from_str::<serde_json::Value>(&raw)
                    .ok()
                    .and_then(|v| v["t"].as_str().map(str::to_owned))
            })
            .collect();
        assert!(browser_json_types.iter().any(|t| t == "clock"));
        assert!(browser_json_types.iter().any(|t| t == "stats"));

        // Click tab "Gear" with mode=5 -> immediate STATPANELS packet echoes mode=5!
        vm.handle_input(
            native_client,
            &json!({"t": "statpanel", "name": "Gear", "mode": 5}).to_string(),
        );
        let packet = nrx
            .try_iter()
            .find_map(|p| match p {
                crate::net::WsPayload::Native(crate::byond_media::STATPANELS, bytes) => Some(bytes),
                _ => None,
            })
            .expect("expected STATPANELS response to statpanel tab click");
        assert_eq!(packet[1], 5, "S->C 106 must echo requested mode byte");
        let expected = crate::byond_media::encode_statpanels_with_mode(
            &["Status".to_string(), "Gear".to_string()],
            1,
            &[crate::byond_media::StatRow {
                label: "Item".to_string(),
                value: crate::byond_media::StatValue::Text("Wrench".to_string()),
                index: 0,
            }],
            5,
        );
        assert_eq!(packet, expected);
    }
}
