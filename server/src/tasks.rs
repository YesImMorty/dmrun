//! Suspendable execution: `sleep`, `spawn`, `set waitfor = FALSE`.
//!
//! BYOND procs can stop anywhere and resume later; a tree-walking interpreter
//! keeps its state on the native stack, so every task (a top-level entry: boot,
//! player input, a spawn) runs on its own stack as a stackful coroutine.
//! `sleep()` suspends the whole call chain of the current task, exactly like
//! BYOND. A proc with `set waitfor = FALSE` runs as a nested task: if it sleeps,
//! control returns to its caller immediately.
//!
//! Aliasing note: suspended frames hold `&mut Vm` while the scheduler keeps
//! using the VM. Only one task runs at a time, and the suspension point goes
//! through `park()` which takes `&mut Vm`, so callers re-read state after it.
//! A production engine would keep interpreter state behind `UnsafeCell`.

use corosensei::stack::{DefaultStack, Stack};
use corosensei::{Coroutine, CoroutineResult, Yielder};
use std::num::NonZeroU64;
use std::rc::Rc;
use std::time::Instant;

use crate::interp::{EndedCallers, ErrorReach, Frame, RtResult, Vm};
use crate::value::Value;

/// Scheduling information for one uninterrupted turn on a coroutine stack.
#[derive(Clone, Copy)]
pub struct TaskTurn {
    start: Instant,
    backlog: bool,
    on_budget: OnBudget,
}

#[derive(Clone, Copy, PartialEq)]
enum OnBudget {
    Yield,
    Heartbeat,
    // A handler admitted between host slices scheduled DM work. Keep the DM
    // clock moving until the interrupted task finishes or sleeps for a delay.
    ServiceInput,
}

pub type Co = Coroutine<TaskTurn, TaskDelay, RtResult<Value>, DefaultStack>;

#[derive(Clone, Copy)]
pub enum TaskDelay {
    Deciseconds(f32),
    Ticks(u64),
    SameTick,
}

impl TaskDelay {
    fn deadline(self, vm: &Vm) -> TimerDeadline {
        match self {
            Self::Deciseconds(delay) => TimerDeadline::Time(vm.time + delay.max(0.0)),
            Self::Ticks(ticks) => TimerDeadline::Tick(vm.clock_tick.saturating_add(ticks)),
            Self::SameTick => TimerDeadline::Time(vm.time),
        }
    }
}

#[derive(Clone, Copy)]
pub enum TimerDeadline {
    Time(f32),
    Tick(u64),
}

/// The most recent scheduler pass, from work already ordered by deadline.
/// A continuation slice resumes its interrupted task without scanning timers.
#[derive(Default)]
pub(crate) struct TimerSample {
    pub(crate) ready: usize,
    pub(crate) skipped: usize,
    pub(crate) late_ds: f32,
}

/// A leading run of future spawns needs no re-scan until either clock
/// reaches its first deadline. Appends and swap-removals in the suffix leave
/// this prefix unchanged. Replacing the queue (snapshot restore) clears it.
#[derive(Clone, Copy)]
pub(crate) struct SleepingPrefix {
    len: usize,
    tick: u64,
    time: f32,
}

impl Default for SleepingPrefix {
    fn default() -> Self {
        Self { len: 0, tick: u64::MAX, time: f32::INFINITY }
    }
}

impl SleepingPrefix {
    fn start(&mut self, len: usize, tick: u64, time: f32) -> usize {
        if self.len > len || tick >= self.tick || time >= self.time {
            *self = Self::default();
        }
        self.len
    }

    fn extend(&mut self, due: TimerDeadline) {
        match due {
            TimerDeadline::Tick(tick) => self.tick = self.tick.min(tick),
            TimerDeadline::Time(time) => self.time = self.time.min(time),
        }
        self.len += 1;
    }
}

impl TimerDeadline {
    // A tick deadline remains tied to the number of world updates when fps
    // changes. Convert to the current time scale only to order ready work
    // with timers that use absolute time (including host-side polling).
    fn time_on_current_clock(self, vm: &Vm) -> f32 {
        match self {
            Self::Time(due) => due,
            Self::Tick(due) => {
                let remaining = i128::from(due) - i128::from(vm.clock_tick);
                vm.time + remaining as f32 * vm.tick_lag()
            }
        }
    }

    fn ready(self, vm: &Vm) -> Option<f32> {
        match self {
            Self::Time(due) if due <= vm.time => Some(due),
            Self::Tick(due) if due <= vm.clock_tick => Some(self.time_on_current_clock(vm)),
            _ => None,
        }
    }
}

pub struct Task {
    pub id: u64,
    pub due: TimerDeadline,
    pub seq: u64,
    pub co: Co,
    /// A host-only pause resumes the last DM turn of the current pass.
    interrupted_tick: Option<Instant>,
    service_input: bool,
}

pub struct YieldCtx {
    pub(crate) id: u64,
    y: *const Yielder<TaskTurn, TaskDelay>,
    turn: TaskTurn,
    rebases: Option<FrameRebase>,
    /// Call depth of whoever resumed this task.
    base_depth: usize,
    /// Active `try` blocks of whoever resumed this task.
    base_try: usize,
    /// Runs a `waitfor = FALSE` call, whose errors belong to the caller until it sleeps
    waitfor: bool,
    /// `.` of a `waitfor = FALSE` body frame (lives on this task's stack).
    dot: Option<*const Value>,
}

/// An immediate spawn copies one frame and rebases pointers to its source.
/// Delayed spawns inherit this context without adding a new rebase.
#[derive(Clone)]
pub(crate) struct FrameRebase {
    from: NonZeroU64,
    to: u64,
    previous: Option<Rc<FrameRebase>>,
}

impl YieldCtx {
    pub(crate) fn identity(&self) -> u64 {
        self.id
    }

    pub fn set_dot(&mut self, p: *const Value) {
        self.dot = Some(p);
    }
}

fn stack_size() -> usize {
    static SIZE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| {
        let default_mb = if cfg!(debug_assertions) { 32 } else { 4 };
        let mb = crate::settings::env_var("DMRUN_FIBER_STACK_MB").ok()
            .and_then(|s| s.parse::<usize>().ok()).filter(|n| (1..=256).contains(n))
            .unwrap_or(default_mb);
        mb << 20
    })
}

fn page_size() -> usize {
    #[cfg(unix)]
    {
        let p = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if p > 0 { p as usize } else { 4096 }
    }
    #[cfg(not(unix))]
    {
        4096
    }
}

/// Native stack a DM call must leave for the natives it runs.
/// Keeps at least `2 * page_size + 128 KiB` of headroom above the guard page
/// (even on 64 KiB-page kernels with `DMRUN_FIBER_STACK_MB=1`), capped safely
/// below the fiber stack size.
pub(crate) fn stack_reserve() -> usize {
    static RESERVE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *RESERVE.get_or_init(|| {
        let size = stack_size();
        let min_reserve = page_size().saturating_mul(2).saturating_add(128 * 1024);
        (size / 8).max(min_reserve).min(size / 2)
    })
}

#[inline(always)]
pub(crate) fn stack_position() -> usize {
    let marker = 0u8;
    std::ptr::addr_of!(marker) as usize
}

pub(crate) enum Entry {
    Spawn(u64),
    Task(Task),
}

#[derive(Default)]
pub(crate) struct SchedulerScratch {
    due: Vec<(f32, u64, Entry)>,
    slots: crate::fast::HashMap<u64, usize>,
}

/// Keeps `due` tasks owned by `Vm::tasks` if an entry unwinds (e.g. `WorldReboot`),
/// preventing `Vec::drain` from dropping and unmapping peer coroutines mid-unwind
/// while `Vm::finish_world()` still runs GC census over `vm.frame_stack`.
struct SchedulerScratchGuard {
    vm: *mut Vm,
    scratch: Option<SchedulerScratch>,
}

impl SchedulerScratchGuard {
    fn new(vm: &mut Vm, scratch: SchedulerScratch) -> Self {
        Self { vm, scratch: Some(scratch) }
    }

    #[inline]
    fn scratch_mut(&mut self) -> &mut SchedulerScratch {
        self.scratch.as_mut().expect("scheduler scratch active")
    }

    fn finish(mut self) {
        if let Some(scratch) = self.scratch.take() {
            debug_assert!(scratch.due.is_empty());
            debug_assert!(scratch.slots.is_empty());
            unsafe { &mut *self.vm }.caches.scheduler = scratch;
        }
    }
}

impl Drop for SchedulerScratchGuard {
    fn drop(&mut self) {
        let Some(mut scratch) = self.scratch.take() else { return };
        let vm = unsafe { &mut *self.vm };
        let mut restored_tasks = false;
        for (_, _, rem) in scratch.due.drain(..) {
            match rem {
                Entry::Spawn(seq) => {
                    scratch.slots.remove(&seq);
                }
                Entry::Task(t) => {
                    vm.tasks.push(t);
                    restored_tasks = true;
                }
            }
        }
        scratch.slots.clear();
        if restored_tasks {
            vm.caches.sleeping_tasks = SleepingPrefix::default();
            vm.caches.sleeping_spawns = SleepingPrefix::default();
        }
        vm.caches.scheduler = scratch;
    }
}
// Nested asynchronous DM calls commonly finish in the same input turn. Keep
// a small number of unwound mappings so their committed pages can be reused.
const SPARE_STACK_LIMIT: usize = 64;
/// BYOND has no limit here and hangs on an endless `sleep(0)` loop
const MAX_EXTRA_PASSES: usize = 256;

/// RAII guard marking `Vm::same_tick_active` for the duration of a tick pass.
struct SameTickGuard {
    vm: *mut Vm,
    prev: bool,
}

impl SameTickGuard {
    fn enter(vm: &mut Vm) -> Self {
        let prev = std::mem::replace(&mut vm.same_tick_active, true);
        Self { vm, prev }
    }
}

impl Drop for SameTickGuard {
    fn drop(&mut self) {
        unsafe {
            (*self.vm).same_tick_active = self.prev;
        }
    }
}

/// RAII guard enabling O(1) eye-move capture during `run_scheduler()` so early
/// tasks (e.g. `SSinput` / `keyLoop`) can flush moved web clients' views before
/// slower tasks (e.g. `SSair` / `SSmobs` / `SSmachinery`) run in the same tick.
struct EarlyTaskMoveGuard {
    vm: *mut Vm,
    prev: bool,
}

impl EarlyTaskMoveGuard {
    fn enter(vm: &mut Vm) -> Self {
        let enable = crate::world::view::early_input_views_active()
            && vm.clients.values().any(|c| c.native.is_none() && c.last_snapshot.is_some());
        let prev = std::mem::replace(&mut vm.caches.early_input_views.capturing_task_moves, enable);
        if enable {
            vm.caches.early_input_views.clear_moved_clients();
            vm.refresh_early_view_custom_eyes();
        }
        Self { vm, prev }
    }
}

impl Drop for EarlyTaskMoveGuard {
    fn drop(&mut self) {
        let vm = unsafe { &mut *self.vm };
        vm.caches.early_input_views.capturing_task_moves = self.prev;
        if !self.prev {
            vm.caches.early_input_views.clear_moved_clients();
            vm.caches.early_input_views.clear_custom_eyes();
        }
    }
}

#[inline(never)]
fn park(vm: &mut Vm, y: *const Yielder<TaskTurn, TaskDelay>, delay: TaskDelay) -> TaskTurn {
    let _ = &vm; // the caller must assume `vm` changed across this call
    unsafe { (*y).suspend(delay) }
}

impl Vm {
    pub(crate) fn current_frame_rebases(&self) -> Option<FrameRebase> {
        self.yielders.last().and_then(|ctx| ctx.rebases.clone())
    }

    pub(crate) fn rebase_spawn_frame(&mut self, from: u64, to: u64) {
        let Some(ctx) = self.yielders.last_mut() else { return };
        let from = NonZeroU64::new(from).expect("spawn source frame");
        debug_assert!(to > from.get());
        ctx.rebases = Some(FrameRebase { from, to, previous: ctx.rebases.take().map(Rc::new) });
    }

    pub(crate) fn resolve_spawn_frame(&self, mut frame: u64) -> u64 {
        let Some(head) = self.yielders.last().and_then(|ctx| ctx.rebases.as_ref()) else { return frame };
        loop {
            let mut next = Some(head);
            let mut replacement = None;
            while let Some(rebase) = next {
                if rebase.from.get() == frame {
                    replacement = Some(rebase.to);
                    break;
                }
                next = rebase.previous.as_deref();
            }
            match replacement {
                Some(id) => frame = id,
                None => return frame,
            }
        }
    }

    pub(crate) fn enter_waitfor(&mut self) {
        if let Some(ctx) = self.yielders.last_mut() {
            ctx.waitfor = true;
        }
    }

    /// A `try` outside of this `waitfor = FALSE` call, or of the ones around it, catches its errors
    pub(crate) fn waitfor_in_try(&self) -> bool {
        self.outer_try && self.yielders.iter().rev().take_while(|ctx| ctx.waitfor).any(|ctx| ctx.base_try > 0)
    }

    /// True when errors should propagate to an enclosing `try` (either in this task or
    /// through an active synchronous `waitfor = FALSE` call).
    #[inline]
    pub(crate) fn in_try(&self) -> bool {
        self.try_depth > 0 || self.waitfor_in_try()
    }

    /// How many bodies of this turn wait for the current one, nested tasks included
    pub(crate) fn calls_below(&self) -> usize {
        self.depth.saturating_sub(self.yielders.first().map_or(0, |ctx| ctx.base_depth))
    }

    pub fn in_task(&self) -> bool {
        !self.yielders.is_empty()
    }

    /// Run `body` as a new task. `Some(result)` if it finished without
    /// sleeping, `None` if it suspended and is now owned by the scheduler.
    pub fn run_task<F>(&mut self, body: F) -> Option<RtResult<Value>>
    where
        F: FnOnce(&mut Vm) -> RtResult<Value> + 'static,
    {
        self.run_task_in(self.current_turn(), body)
    }

    fn current_turn(&self) -> TaskTurn {
        self.yielders.last().map(|ctx| ctx.turn).unwrap_or_else(|| TaskTurn {
            // Share the active tick start once the tick loop has begun so
            // input handlers and world/Tick() respect remaining tick budget on
            // `sleep(-1)`. During boot or standalone tests without a fresh
            // tick start, fall back to `Instant::now()`.
            start: if self.tick_count > 0
                && self.tick_start.elapsed() < std::time::Duration::from_secs(5)
            {
                self.tick_start
            } else {
                Instant::now()
            },
            backlog: false,
            on_budget: OnBudget::Yield,
        })
    }

    fn run_task_in<F>(&mut self, turn: TaskTurn, body: F) -> Option<RtResult<Value>>
    where
        F: FnOnce(&mut Vm) -> RtResult<Value> + 'static,
    {
        let rebases = self.current_frame_rebases();
        self.task_count += 1;
        let task_id = self.task_count;
        let vm_ptr: *mut Vm = self;
        let stack = self.spare_stacks.pop()
            .unwrap_or_else(|| DefaultStack::new(stack_size()).expect("coroutine stack"));
        let floor = stack.limit().get().saturating_add(stack_reserve());
        let co: Co = Coroutine::with_stack(stack, move |y: &Yielder<TaskTurn, TaskDelay>, turn| {
            let vm = unsafe { &mut *vm_ptr };
            vm.stack_floor = floor;
            let base_depth = vm.depth;
            let base_try = vm.try_depth;
            vm.outer_try |= base_try > 0;
            vm.try_depth = 0; // a new task starts outside any try
            vm.yielders.push(YieldCtx { id: task_id, y, turn, rebases, base_depth, base_try, waitfor: false, dot: None });
            let r = body(vm);
            if let Some(ctx) = vm.yielders.pop() {
                vm.try_depth = ctx.base_try;
            }
            r
        });
        self.resume_task(co, task_id, turn)
    }

    fn resume_task(&mut self, mut co: Co, task_id: u64, mut turn: TaskTurn) -> Option<RtResult<Value>> {
        // A bug in the runtime (Rust panic) kills this task, not the server.
        let stack_floor = self.stack_floor;
        let (ylen, depth, try_depth, frames) = (self.yielders.len(), self.depth, self.try_depth, self.call_stack.len());
        let (error_reach, outer_try) = (self.error_reach, self.outer_try);
        let r = loop {
            // A waitfor=FALSE call runs synchronously until its first yield.
            // Bill just this slice to the resumer's children. The nested
            // task's own accumulators can include work from earlier ticks.
            let child_start = ((ylen != 0 || depth != 0)
                && (self.profile.enabled || crate::interp::proc_stats_enabled()))
                .then(Instant::now);
            let parent_timing = (std::mem::take(&mut self.child_ns), std::mem::take(&mut self.profile.paused_ns));
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| co.resume(turn)));
            self.stack_floor = stack_floor;
            (self.child_ns, self.profile.paused_ns) = parent_timing;
            self.error_reach = error_reach;
            self.outer_try = outer_try;
            if ylen == 0 {
                self.ended_callers = EndedCallers::default();
            }
            if let Some(start) = child_start {
                self.child_ns = self.child_ns.saturating_add(start.elapsed().as_nanos() as u64);
            }
            let result = match r {
                Ok(r) => r,
                Err(p) => {
                    // Unwind our bookkeeping to what the resumer had.
                    self.discard_task_frames(task_id);
                    self.parked.remove(&task_id);
                    self.yielders.truncate(ylen);
                    self.call_stack.truncate(frames);
                    self.depth = depth;
                    self.try_depth = try_depth;
                    if p.is::<crate::WorldStopped>() || p.is::<crate::standby::WorldReboot>() {
                        std::panic::resume_unwind(p);
                    }
                    self.abort_savefile_task(task_id);
                    let msg = p
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "panic".into());
                    eprintln!("[dmrun] internal error (task dropped): {msg}");
                    return Some(Ok(Value::Null));
                }
            };
            // A host heartbeat preserves nested waitfor=0 calls. Relay it up
            // the coroutine chain without returning a DM result to the caller.
            if matches!(result, CoroutineResult::Yield(TaskDelay::Deciseconds(d)) if d < 0.0) && self.in_task() {
                self.sleep_task(-1.0);
                turn = self.current_turn();
            } else {
                break result;
            }
        };
        match r {
            CoroutineResult::Return(r) => {
                // Sleeping coroutines retain their own stacks.
                if self.spare_stacks.len() < SPARE_STACK_LIMIT {
                    self.spare_stacks.push(co.into_stack());
                }
                self.gc_finish_task(task_id);
                if r.is_err() { self.ext.sf.cancel_exit(task_id); }
                if self.ext.sf.deferred_exit.is_some() {
                    if let Err(e) = self.finish_savefile_exit(task_id) {
                        eprintln!("[savefile] deferred world stop failed: {}", e.msg);
                        return Some(Err(e));
                    }
                }
                Some(r)
            }
            CoroutineResult::Yield(delay) => {
                self.task_seq += 1;
                let due = delay.deadline(self);
                let heartbeat = matches!(delay, TaskDelay::Deciseconds(d) if d < 0.0);
                let interrupted_tick = heartbeat.then_some(self.tick_start);
                let service_input = turn.on_budget == OnBudget::ServiceInput && matches!(delay, TaskDelay::Deciseconds(0.0));
                let task = Task { id: task_id, due, seq: self.task_seq, co, interrupted_tick, service_input };
                if matches!(delay, TaskDelay::SameTick) {
                    self.same_tick_tasks.push_back(task);
                } else {
                    self.tasks.push(task);
                    if heartbeat {
                        let last = self.tasks.len() - 1;
                        self.tasks.swap(0, last);
                        self.caches.sleeping_tasks = SleepingPrefix::default();
                    }
                }
                None
            }
        }
    }

    /// Run a top-level entry point as a task and report its runtime error.
    pub fn top_level<F>(&mut self, body: F)
    where
        F: FnOnce(&mut Vm) -> RtResult<Value> + 'static,
    {
        self.top_level_in(self.current_turn(), body);
    }

    fn top_level_in<F>(&mut self, turn: TaskTurn, body: F) -> bool
    where
        F: FnOnce(&mut Vm) -> RtResult<Value> + 'static,
    {
        self.budget = 0;
        let roots = crate::gc::TemporaryRoots::new(self);
        let result = self.run_task_in(turn, body);
        let completed = result.is_some();
        if let Some(Err(e)) = result {
            self.report(&e);
        }
        drop(roots);
        if let Err(e) = self.collect_garbage_for_tick() {
            self.report(&e);
        }
        completed
    }

    /// True when DM `sleep(0)` / `spawn(0)` should enqueue into the dedicated
    /// same-tick immediate FIFO queues (either inside an active tick pass or
    /// between heartbeat continuation slices of the current tick).
    #[inline]
    pub(crate) fn should_queue_same_tick(&self) -> bool {
        self.same_tick_active || self.continuing_pass()
    }

    /// Queue a compiled `spawn(0)` directly into `same_tick_spawns` without
    /// touching `self.spawns` or pinning `SleepingPrefix`.
    pub(crate) fn queue_same_tick_spawn_compiled(
        &mut self,
        f: &Frame,
        cp: &Rc<crate::vm_code::CProc>,
        block_idx: u16,
        ast_block: &'static dm::ast::Block,
    ) {
        self.task_seq += 1;
        let rebases = self.current_frame_rebases();
        let frame = f.fork(false);
        self.gc_retain_frame(&frame);
        self.same_tick_spawns.push_back(crate::interp::Spawned {
            due: TimerDeadline::Time(self.time),
            seq: self.task_seq,
            block: ast_block,
            compiled: Some((cp.clone(), block_idx)),
            frame,
            rebases,
        });
    }

    /// Clear cached call ICs on compiled procs queued in `same_tick_spawns`
    /// during hot-reload invalidation.
    pub(crate) fn clear_same_tick_spawn_ics(&self, names: &crate::fast::HashSet<&'static str>) {
        for s in &self.same_tick_spawns {
            if let Some((cp, _)) = &s.compiled {
                cp.clear_call_ics_for(names);
                if names.contains(cp.pname) {
                    cp.parent_entry.clear();
                }
            }
        }
    }

    /// Flush any remaining same-tick immediate work back into `spawns`/`tasks`
    /// so future ticks, snapshots, and shutdown observe them.
    pub(crate) fn flush_same_tick_queues(&mut self) {
        if !self.same_tick_spawns.is_empty() {
            self.spawns.extend(self.same_tick_spawns.drain(..));
            self.caches.sleeping_spawns = SleepingPrefix::default();
        }
        if !self.same_tick_tasks.is_empty() {
            self.tasks.extend(self.same_tick_tasks.drain(..));
            self.caches.sleeping_tasks = SleepingPrefix::default();
        }
    }

    /// A backlogged DM timer can run at a regular sleep(0) boundary. When
    /// only the host heartbeat is late, stock keeps the current DM turn.
    pub(crate) fn negative_sleep_delay(&self) -> Option<f32> {
        self.defer_same_tick_sleep.set(false);
        let turn = self.yielders.last()?.turn;
        if turn.backlog {
            return Some(0.0);
        }
        let tick_budget = self.tick_lag() * 0.1 * self.fast_init_tick_budget_scale();
        if turn.start.elapsed().as_secs_f32() >= tick_budget {
            if turn.on_budget == OnBudget::Heartbeat {
                Some(-1.0)
            } else {
                self.defer_same_tick_sleep.set(true);
                Some(0.0)
            }
        } else {
            None
        }
    }

    /// Positive DM timers round down to a whole number of ticks, with a
    /// minimum delay of one tick. A zero delay still uses the immediate queue.
    fn dm_timer_delay(&self, deciseconds: f32) -> TaskDelay {
        if deciseconds > 0.0 {
            TaskDelay::Ticks(((deciseconds / self.tick_lag()).floor() as u64).max(1))
        } else {
            TaskDelay::Deciseconds(deciseconds)
        }
    }

    pub(crate) fn dm_spawn_deadline(&self, deciseconds: f32) -> TimerDeadline {
        self.dm_timer_delay(deciseconds).deadline(self)
    }

    pub(crate) fn sleep_dm_task(&mut self, deciseconds: f32) -> bool {
        let deferred = self.defer_same_tick_sleep.replace(false);
        let delay = if deciseconds > 0.0 {
            TaskDelay::Ticks(((deciseconds / self.tick_lag()).floor() as u64).max(1))
        } else if deciseconds < 0.0 {
            TaskDelay::Deciseconds(deciseconds)
        } else if !deferred && self.should_queue_same_tick() {
            TaskDelay::SameTick
        } else {
            TaskDelay::Deciseconds(0.0)
        };
        self.sleep_task_for(delay)
    }

    pub fn sleep_task(&mut self, deciseconds: f32) -> bool {
        self.sleep_task_for(TaskDelay::Deciseconds(deciseconds))
    }

    /// `sleep(delay)`: suspend the current task. Returns false when not in a
    /// task (then the caller just continues).
    fn sleep_task_for(&mut self, delay: TaskDelay) -> bool {
        let Some(ctx) = self.yielders.pop() else { return false };
        self.sleep_seq = self.sleep_seq.wrapping_add(1);
        let my_depth = self.depth;
        let my_try = self.try_depth;
        let heartbeat = matches!(delay, TaskDelay::Deciseconds(d) if d < 0.0);
        let resumed_budget = if heartbeat { self.budget } else { 0 };
        let error_reach = if heartbeat { self.error_reach } else { ErrorReach::Log };
        let outer_try = heartbeat && self.outer_try;
        let due = delay.deadline(self).time_on_current_clock(self);
        let my_frames = self.call_stack.split_off(ctx.base_depth.min(self.call_stack.len()));
        static TRACE_SLEEP_DS: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
        let threshold = TRACE_SLEEP_DS.get_or_init(|| crate::settings::env_var("DMRUN_TRACE_SLEEP_DS").ok()
            .and_then(|s| s.parse().ok()).unwrap_or(f32::INFINITY));
        let delay_ds = due - self.time;
        if delay_ds >= *threshold {
            let stack: Vec<_> = my_frames.iter().rev().take(12).map(|(ty, name)| {
                format!("{}/{}", self.type_path(*ty).trim_end_matches('/'), name)
            }).collect();
            eprintln!("[sleep] tick={} delay_ds={delay_ds} stack={}", self.tick_count, stack.join(" <- "));
        }
        self.parked.insert(ctx.id, (due, my_frames));
        self.depth = ctx.base_depth;
        self.try_depth = ctx.base_try;
        // The frame is still alive on this task's stack while we read it.
        let dot = ctx.dot.map(|p| unsafe { (*p).clone() });
        if let Some(value) = &dot {
            self.gc_retain(value);
        }
        if let Some(old) = std::mem::replace(&mut self.suspend_dot, dot) {
            self.gc_release(&old);
        }
        let timing = (self.child_ns, self.profile.paused_ns, (self.profile.enabled || crate::interp::proc_stats_enabled()).then(Instant::now));
        let trace = crate::profiler::park_procs(ctx.id);
        let stack_floor = self.stack_floor;
        let mut ended_callers = EndedCallers::default();
        if self.ended_callers.below > ctx.base_depth + 1 {
            std::mem::swap(&mut ended_callers, &mut self.ended_callers);
        }
        let turn = park(self, ctx.y, delay);
        self.stack_floor = stack_floor;
        drop(trace);
        self.child_ns = timing.0;
        self.profile.paused_ns = timing.1 + timing.2.map_or(0, |t| t.elapsed().as_nanos() as u64);
        if let Some(old) = self.suspend_dot.take() {
            self.gc_release(&old);
        }
        // Resumed, possibly by the scheduler at another depth.
        let (_, my_frames) = self.parked.remove(&ctx.id).expect("parked task frames");
        let base = self.depth;
        let base_try = self.try_depth;
        self.depth = base + (my_depth - ctx.base_depth);
        self.try_depth = my_try;
        self.error_reach = error_reach;
        self.outer_try = outer_try;
        if ended_callers.below != 0 {
            self.ended_callers = EndedCallers { below: base + (ended_callers.below - ctx.base_depth), ..ended_callers };
        }
        self.call_stack.extend(my_frames);
        self.yielders.push(YieldCtx { id: ctx.id, y: ctx.y, turn, rebases: ctx.rebases, base_depth: base, base_try, waitfor: heartbeat && ctx.waitfor, dot: ctx.dot });
        self.budget = resumed_budget;
        true
    }

    /// Where every suspended task is waiting (diagnostics).
    pub fn dump_parked(&self) {
        let mut v: Vec<_> = self.parked.values().collect();
        v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        eprintln!("[tasks] {} suspended at time {}", v.len(), self.time);
        for (due, frames) in v.iter().take(25) {
            let s: Vec<String> =
                frames.iter().rev().take(6).map(|(t, n)| format!("{}/{}", self.type_path(*t).trim_end_matches('/'), n)).collect();
            eprintln!("  due {due}: {}", s.join(" <- "));
        }
    }

    pub(crate) fn continuing_pass(&self) -> bool {
        self.tasks.first().is_some_and(|t| t.interrupted_tick.is_some())
    }

    fn resume_sleeper(&mut self, t: Task, mut turn: TaskTurn) -> bool {
        if t.service_input {
            turn.on_budget = OnBudget::ServiceInput;
        }
        self.budget = 0;
        let result = self.resume_task(t.co, t.id, turn);
        let completed = result.is_some();
        if let Some(Err(e)) = result {
            self.report(&e);
        }
        if let Err(e) = self.collect_garbage_for_tick() {
            self.report(&e);
        }
        completed
    }

    #[cold]
    fn format_task_proc_label(
        &self,
        proc_info: Option<(dm::objtree::NodeIndex, &'static str)>,
        fallback: &'static str,
    ) -> String {
        match proc_info {
            Some((ty, name)) => {
                let owner = self.type_path(ty).trim_end_matches('/');
                if owner.is_empty() {
                    format!("/proc/{name}")
                } else {
                    format!("{owner}/{name}")
                }
            }
            None => fallback.to_owned(),
        }
    }

    /// A signal stops the normal tick loop. Resume the world's finalizer
    /// across sleeps without running another ordinary Tick or accepting input.
    pub(crate) fn finish_world(&mut self) {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.run_world_del())) {
            if !payload.is::<crate::standby::WorldReboot>() {
                std::panic::resume_unwind(payload);
            }
        }
    }

    fn run_world_del(&mut self) {
        let Some(ty) = self.find_type("/world") else { return };
        let Some((owner, idx)) = self.find_proc(ty, "Del") else { return };
        if self.active_proc_at(owner, idx, "Del").is_none_or(|pv| pv.location.is_builtins()) {
            return;
        }
        self.flush_same_tick_queues();
        let prev_finishing = std::mem::replace(&mut self.finishing_world, true);
        let world = Value::Ref(self.world);
        let id = self.task_count + 1;
        self.top_level(move |vm| vm.call_proc(world, "Del", vec![], Value::Null));
        let deadline = Instant::now() + std::time::Duration::from_secs(25);
        while let Some(pos) = self.tasks.iter().position(|t| t.id == id) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let due = self.tasks[pos].due.time_on_current_clock(self);
            let delay = (due - self.time).max(0.0);
            if remaining.is_zero() || f64::from(delay) * 0.1 > remaining.as_secs_f64() {
                eprintln!("[dmrun] world/Del exceeded shutdown sleep budget");
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs_f64(f64::from(delay) * 0.1));
            self.caches.sleeping_tasks = SleepingPrefix::default();
            let task = self.tasks.swap_remove(pos);
            self.time = self.time.max(due);
            if let TimerDeadline::Tick(tick) = task.due {
                self.clock_tick = self.clock_tick.max(tick);
            }
            self.tick_start = Instant::now();
            self.resume_sleeper(task, self.current_turn());
        }
        self.finishing_world = prev_finishing;
        if let Err(e) = self.collect_garbage() {
            self.report(&e);
        }
    }

    /// Return false if the last runnable turn still needs another host slice.
    pub fn run_scheduler(&mut self) -> bool {
        let _active = SameTickGuard::enter(self);
        let _early_moves = EarlyTaskMoveGuard::enter(self);
        let finished = self.run_due_work();
        if !finished {
            return false;
        }
        self.drain_same_tick_passes(MAX_EXTRA_PASSES)
    }

    /// Run `/world/Tick()` with same-tick immediate draining before `world.time`
    /// advances. Returns `false` if a host heartbeat split was triggered.
    pub(crate) fn run_world_tick_proc(&mut self, world: Value) -> bool {
        let _active = SameTickGuard::enter(self);
        self.top_level(move |vm| vm.call_proc(world, "Tick", Vec::new(), Value::Null));
        if self.continuing_pass() {
            return false;
        }
        self.drain_same_tick_passes(MAX_EXTRA_PASSES)
    }

    /// Drain queued same-tick DM `spawn(0)` / `sleep(0)` work in FIFO pass order,
    /// without scanning `self.spawns`/`self.tasks` or waking host pollers.
    /// Returns `false` if a task suspended on a host heartbeat (`continuing_pass()`).
    pub(crate) fn drain_same_tick_passes(&mut self, max_passes: usize) -> bool {
        let _active = SameTickGuard::enter(self);
        let track_slow = crate::flight_recorder::enabled();
        let mut extra_ready = 0usize;

        for pass_idx in 0..max_passes {
            if self.same_tick_spawns.is_empty() && self.same_tick_tasks.is_empty() {
                break;
            }
            if self.tick_start.elapsed() >= self.scheduler_slice_budget() {
                break;
            }
            let pass_limit_seq = self.task_seq;
            let pass_start = Instant::now();
            let slice_budget = self.scheduler_slice_budget();

            loop {
                let next_spawn_seq = self
                    .same_tick_spawns
                    .front()
                    .map(|s| s.seq)
                    .filter(|&seq| seq <= pass_limit_seq);
                let next_task_seq = self
                    .same_tick_tasks
                    .front()
                    .map(|t| t.seq)
                    .filter(|&seq| seq <= pass_limit_seq);
                let pick_spawn = match (next_spawn_seq, next_task_seq) {
                    (Some(ss), Some(ts)) => ss <= ts,
                    (Some(_), None) => true,
                    (None, Some(_)) => false,
                    (None, None) => break,
                };
                let has_more_in_pass = if pick_spawn {
                    self.same_tick_spawns.get(1).is_some_and(|s| s.seq <= pass_limit_seq)
                        || next_task_seq.is_some()
                } else {
                    self.same_tick_tasks.get(1).is_some_and(|t| t.seq <= pass_limit_seq)
                        || next_spawn_seq.is_some()
                };
                let turn = TaskTurn {
                    start: self.tick_start,
                    backlog: false,
                    on_budget: if has_more_in_pass { OnBudget::Yield } else { OnBudget::Heartbeat },
                };
                extra_ready += 1;
                let entry_start = track_slow.then(Instant::now);
                let (entry_completed, proc_info, fallback) = if pick_spawn {
                    let s = self.same_tick_spawns.pop_front().expect("same-tick spawn present");
                    self.gc_release_spawn(&s.frame);
                    let (block, compiled, frame, rebases) = (s.block, s.compiled, s.frame, s.rebases);
                    let spawn_proc = track_slow
                        .then(|| {
                            compiled
                                .as_ref()
                                .map(|(cp, _)| (cp.ty, cp.pname))
                                .or_else(|| frame.proc.map(|(ty, _, name)| (ty, name)))
                        })
                        .flatten();
                    let completed = self.top_level_in(turn, move |vm| {
                        if let Some(ctx) = vm.yielders.last_mut() {
                            ctx.rebases = rebases;
                        }
                        let mut f = frame;
                        match compiled {
                            Some((cp, spawn_idx)) => vm.exec_spawned_compiled(&mut f, &cp, spawn_idx),
                            None => vm.exec_spawned(&mut f, block),
                        }
                    });
                    (completed, spawn_proc, "task:spawn")
                } else {
                    let t = self.same_tick_tasks.pop_front().expect("same-tick task present");
                    let task_proc = track_slow
                        .then(|| self.parked.get(&t.id).and_then(|(_, frames)| frames.last().copied()))
                        .flatten();
                    let completed = self.resume_sleeper(t, turn);
                    (completed, task_proc, "task:sleeper")
                };
                if let Some(entry_start) = entry_start {
                    let elapsed = entry_start.elapsed();
                    if elapsed >= crate::flight_recorder::SLOW_SPAN_THRESHOLD {
                        let label = self.format_task_proc_label(proc_info, fallback);
                        crate::flight_recorder::record_slow_span(label, elapsed);
                    }
                }
                if self.continuing_pass() {
                    self.caches.early_input_views.clear_moved_clients();
                    self.caches.timer_sample.ready += extra_ready;
                    return false;
                }
                let still_in_pass = self.same_tick_spawns.front().is_some_and(|s| s.seq <= pass_limit_seq)
                    || self.same_tick_tasks.front().is_some_and(|t| t.seq <= pass_limit_seq);
                if still_in_pass
                    && self.tick_start.elapsed() >= slice_budget
                    && (entry_completed || pass_start.elapsed() >= slice_budget)
                {
                    self.caches.early_input_views.clear_moved_clients();
                    break;
                }
                if self.caches.early_input_views.has_pending_task_moves() {
                    let has_more_same_tick = still_in_pass
                        || (pass_idx + 1 < max_passes
                            && (!self.same_tick_spawns.is_empty() || !self.same_tick_tasks.is_empty()));
                    if has_more_same_tick && self.tick_start.elapsed() < slice_budget {
                        self.flush_task_early_views();
                    } else {
                        self.caches.early_input_views.clear_moved_clients();
                    }
                }
            }
        }

        self.caches.timer_sample.ready += extra_ready;
        self.flush_same_tick_queues();
        true
    }

    fn run_due_work(&mut self) -> bool {
        self.caches.timer_sample = TimerSample::default();
        let track_slow = crate::flight_recorder::enabled();
        if let Some(logical_start) = self.tasks.first().and_then(|t| t.interrupted_tick) {
            let t = self.tasks.swap_remove(0);
            let task_proc = track_slow
                .then(|| self.parked.get(&t.id).and_then(|(_, frames)| frames.last().copied()))
                .flatten();
            let entry_start = track_slow.then(Instant::now);
            let start = std::mem::replace(&mut self.tick_start, logical_start);
            // Host I/O can enqueue new work between slices (e.g. a Topic
            // handler that sleeps). On its next budget check, let the DM
            // clock advance so the new work gets an ordinary scheduler pass.
            let on_budget = if t.seq == self.task_seq { OnBudget::Heartbeat } else { OnBudget::ServiceInput };
            self.resume_sleeper(t, TaskTurn { start, backlog: false, on_budget });
            self.tick_start = start;
            if let Some(entry_start) = entry_start {
                let elapsed = entry_start.elapsed();
                if elapsed >= crate::flight_recorder::SLOW_SPAN_THRESHOLD {
                    let label = self.format_task_proc_label(task_proc, "task:sleeper");
                    crate::flight_recorder::record_slow_span(label, elapsed);
                }
            }
            if self.caches.early_input_views.has_pending_task_moves() {
                let has_more_same_tick =
                    !self.same_tick_spawns.is_empty() || !self.same_tick_tasks.is_empty();
                if !self.continuing_pass()
                    && has_more_same_tick
                    && self.tick_start.elapsed() < self.scheduler_slice_budget()
                {
                    self.flush_task_early_views();
                } else {
                    self.caches.early_input_views.clear_moved_clients();
                }
            }
            return !self.continuing_pass();
        }

        let now = self.time;
        let mut scratch = std::mem::take(&mut self.caches.scheduler);
        let SchedulerScratch { due, slots } = &mut scratch;
        // Keep due spawn frames in self.spawns until their turn: an earlier
        // task can run the collector, and the detached frame is not a root.
        let mut sleeping = self.caches.sleeping_spawns;
        let start = sleeping.start(self.spawns.len(), self.clock_tick, self.time);
        for (index, spawn) in self.spawns.iter().enumerate().skip(start) {
            if let Some(deadline) = spawn.due.ready(self) {
                slots.insert(spawn.seq, index);
                due.push((deadline, spawn.seq, Entry::Spawn(spawn.seq)));
            } else if index == sleeping.len {
                // Stop at the first runnable slot. A later swap_remove can
                // move a reentrant spawn into that slot during this pass.
                sleeping.extend(spawn.due);
            }
        }
        self.caches.sleeping_spawns = sleeping;
        let mut sleepers = self.caches.sleeping_tasks;
        let mut i = sleepers.start(self.tasks.len(), self.clock_tick, self.time);
        while i < self.tasks.len() {
            if let Some(deadline) = self.tasks[i].due.ready(self) {
                let t = self.tasks.swap_remove(i);
                due.push((deadline, t.seq, Entry::Task(t)));
            } else {
                sleepers.extend(self.tasks[i].due);
                i += 1;
            }
        }
        self.caches.sleeping_tasks = sleepers;
        // Sort descending so `pop()` yields entries in ascending `(deadline, seq)` order
        // while keeping unpopped `Entry::Task` coroutines owned by `SchedulerScratchGuard`.
        due.sort_unstable_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.1.cmp(&a.1))
        });
        self.caches.timer_sample = TimerSample {
            ready: due.len(),
            skipped: start,
            late_ds: due.last().map_or(0.0, |(deadline, ..)| (now - deadline).max(0.0)),
        };
        let scheduler_start = Instant::now();
        let slice_budget = self.scheduler_slice_budget();
        let mut guard = SchedulerScratchGuard::new(self, scratch);
        while let Some((_, _, entry)) = guard.scratch_mut().due.pop() {
            let next_deadline = guard.scratch_mut().due.last().map(|(d, ..)| *d);
            let turn = TaskTurn {
                start: self.tick_start,
                // A host-side absolute timer can fall between DM ticks.
                // Being within one tick is not a missed turn.
                backlog: next_deadline.is_some_and(|next| next + self.tick_lag() < now),
                on_budget: if next_deadline.is_none() { OnBudget::Heartbeat } else { OnBudget::Yield },
            };
            let entry_start = track_slow.then(Instant::now);
            let (entry_completed, proc_info, fallback) = match entry {
                Entry::Spawn(seq) => {
                    let index = guard.scratch_mut().slots.remove(&seq).expect("due spawn remains queued");
                    let s = self.spawns.swap_remove(index);
                    // Only a moved member of this snapshot needs a new slot.
                    // Reentrant appends stay rooted and enter the next pass.
                    if let Some(slot) = self.spawns.get(index).and_then(|moved| guard.scratch_mut().slots.get_mut(&moved.seq)) {
                        *slot = index;
                    }
                    self.gc_release_spawn(&s.frame);
                    let (block, compiled, frame, rebases): (_, _, Frame, _) = (s.block, s.compiled, s.frame, s.rebases);
                    let spawn_proc = track_slow
                        .then(|| {
                            compiled
                                .as_ref()
                                .map(|(cp, _)| (cp.ty, cp.pname))
                                .or_else(|| frame.proc.map(|(ty, _, name)| (ty, name)))
                        })
                        .flatten();
                    let completed = self.top_level_in(turn, move |vm| {
                        if let Some(ctx) = vm.yielders.last_mut() { ctx.rebases = rebases; }
                        let mut f = frame;
                        match compiled {
                            Some((cp, spawn_idx)) => vm.exec_spawned_compiled(&mut f, &cp, spawn_idx),
                            None => vm.exec_spawned(&mut f, block),
                        }
                    });
                    (completed, spawn_proc, "task:spawn")
                }
                Entry::Task(t) => {
                    let task_proc = track_slow
                        .then(|| self.parked.get(&t.id).and_then(|(_, frames)| frames.last().copied()))
                        .flatten();
                    let completed = self.resume_sleeper(t, turn);
                    (completed, task_proc, "task:sleeper")
                }
            };
            if let Some(entry_start) = entry_start {
                let elapsed = entry_start.elapsed();
                if elapsed >= crate::flight_recorder::SLOW_SPAN_THRESHOLD {
                    let label = self.format_task_proc_label(proc_info, fallback);
                    crate::flight_recorder::record_slow_span(label, elapsed);
                }
            }
            // Inter-task time slicing: once forward progress is made and the
            // tick's slice budget is exhausted, defer remaining due entries to
            // the next tick in their original deadline/sequence order.
            if !guard.scratch_mut().due.is_empty()
                && self.tick_start.elapsed() >= slice_budget
                && (entry_completed || scheduler_start.elapsed() >= slice_budget)
            {
                self.caches.early_input_views.clear_moved_clients();
                let scratch = guard.scratch_mut();
                for (_, _, rem) in scratch.due.drain(..) {
                    match rem {
                        Entry::Spawn(seq) => {
                            scratch.slots.remove(&seq);
                        }
                        Entry::Task(t) => {
                            self.tasks.push(t);
                        }
                    }
                }
                self.caches.sleeping_tasks = SleepingPrefix::default();
                self.caches.sleeping_spawns = SleepingPrefix::default();
                break;
            }
            if self.caches.early_input_views.has_pending_task_moves() {
                let has_more_due = !guard.scratch_mut().due.is_empty()
                    || !self.same_tick_spawns.is_empty()
                    || !self.same_tick_tasks.is_empty();
                if has_more_due
                    && !self.continuing_pass()
                    && self.tick_start.elapsed() < slice_budget
                {
                    self.flush_task_early_views();
                } else {
                    self.caches.early_input_views.clear_moved_clients();
                }
            }
        }
        guard.finish();
        !self.continuing_pass()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::rc::Rc;

    fn test_vm() -> Vm {
        let ctx = Box::leak(Box::new(dm::Context::default()));
        let tree = Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins()));
        Vm::new(ctx, tree, PathBuf::from("."), Default::default())
    }

    #[test]
    fn sleeping_prefix_expires_exactly_on_either_deadline_or_queue_replacement() {
        let mut prefix = SleepingPrefix::default();
        prefix.extend(TimerDeadline::Tick(70));
        prefix.extend(TimerDeadline::Time(6.5));
        prefix.extend(TimerDeadline::Tick(23));
        prefix.extend(TimerDeadline::Time(8.0));
        assert_eq!(prefix.start(4, 22, 6.49), 4);
        assert_eq!(prefix.start(5, 22, 6.49), 4, "new tail must be scanned");
        let mut by_time = prefix;
        let mut shorter = prefix;
        assert_eq!(by_time.start(4, 22, 6.5), 0);
        assert_eq!(shorter.start(3, 22, 6.49), 0);
        assert_eq!(prefix.start(4, 23, 6.49), 0);
        prefix.extend(TimerDeadline::Tick(40));
        assert_eq!(prefix.start(4, 39, 20.0), 1, "old minima must not persist");
    }

    #[test]
    fn profiled_resumer_charges_only_the_active_slice_of_nested_tasks() {
        let mut vm = test_vm();
        let charges = Rc::new(Cell::new([0u64; 3]));
        let output = charges.clone();
        let resumed = Rc::new(Cell::new(false));
        let finished = resumed.clone();
        vm.child_ns = 13;
        vm.profile.enabled = true;
        vm.profile.paused_ns = 17;
        let result = vm.run_task(move |vm| {
            vm.child_ns = 29;
            let start = vm.child_ns;
            let immediate = vm.run_task(|_| Ok(Value::Null));
            let first = vm.child_ns;
            let sleeping = vm.run_task(move |vm| {
                vm.child_ns = 1 << 59; // Distinct sentinel on the child's stack.
                vm.sleep_task(1.0);
                finished.set(vm.child_ns == 1 << 59);
                Ok(Value::Null)
            });
            if matches!(immediate, Some(Ok(_))) && sleeping.is_none() {
                output.set([start, first, vm.child_ns]);
            }
            Ok(Value::Null)
        });
        assert!(matches!(result, Some(Ok(_))));
        let [start, first, second] = charges.get();
        assert_eq!(start, 29);
        assert!(first > start && second > first && second < 1 << 59);
        assert_eq!((vm.child_ns, vm.profile.paused_ns), (13, 17));
        vm.time = 3.0;
        vm.tick_start = Instant::now();
        vm.run_scheduler();
        assert_eq!((vm.child_ns, vm.profile.paused_ns), (13, 17));
        assert!(resumed.get());
        assert!(vm.parked.is_empty());
    }

    #[test]
    fn negative_sleep_services_overdue_work_and_refreshes_the_resumed_turn() {
        let mut vm = test_vm();
        let order = Rc::new(std::cell::RefCell::new(Vec::new()));
        let first = order.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(1.0);
            // A nested waitfor=0 or immediate spawn inherits the backlog.
            let nested = first.clone();
            assert!(vm.run_task(move |vm| {
                assert_eq!(vm.negative_sleep_delay(), Some(0.0));
                vm.global_sleep("sleep", &[Value::Num(-1.0)])?;
                assert_eq!(vm.negative_sleep_delay(), None);
                nested.borrow_mut().push(3);
                Ok(Value::Null)
            }).is_none());
            first.borrow_mut().push(1);
            Ok(Value::Null)
        });
        let second = order.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(2.0);
            second.borrow_mut().push(2);
            Ok(Value::Null)
        });

        vm.time = 5.0;
        vm.tick_start = Instant::now();
        vm.run_scheduler();
        assert_eq!(order.borrow().as_slice(), &[1, 2, 3]);
        assert_eq!(vm.caches.timer_sample.ready, 3);
        assert_eq!(vm.caches.timer_sample.late_ds, 4.0);
        vm.tick_start = Instant::now();
        vm.run_scheduler();
        assert_eq!(vm.caches.timer_sample.late_ds, 0.0);
    }

    #[test]
    fn endless_zero_sleeps_share_the_tick_and_host_polling_waits_for_the_next() {
        let mut vm = test_vm();
        vm.set_fast_init_tick_budget_scale(100.0);
        let counts = Rc::new(Cell::new([0usize; 3]));
        let bump = |i: usize| {
            let counts = counts.clone();
            move || {
                let mut c = counts.get();
                c[i] += 1;
                counts.set(c);
            }
        };
        let poll = bump(2);
        vm.top_level(move |vm| loop {
            vm.sleep_task(0.0);
            poll();
        });
        vm.tick_start = Instant::now();
        assert!(vm.run_scheduler() && vm.run_scheduler());
        assert_eq!(counts.get(), [0, 0, 2]);

        let (endless, timer) = (bump(0), bump(1));
        vm.top_level(move |vm| loop {
            vm.global_sleep("sleep", &[Value::Num(0.0)])?;
            endless();
        });
        vm.top_level(move |vm| loop {
            vm.sleep_task(1.0);
            timer();
        });
        for tick in 1..=3 {
            vm.time += 1.0;
            vm.tick_start = Instant::now();
            assert!(vm.run_scheduler());
            assert_eq!(counts.get(), [tick * (MAX_EXTRA_PASSES + 1), tick, 2 + tick]);
        }
        vm.tick_start = Instant::now() - std::time::Duration::from_secs(100);
        assert!(vm.run_scheduler());
        assert_eq!(counts.get()[0], 3 * (MAX_EXTRA_PASSES + 1) + 1);
    }

    #[test]
    fn exhausted_tick_hands_off_to_a_same_tick_peer() {
        let mut vm = test_vm();
        let order = Rc::new(std::cell::RefCell::new(Vec::new()));
        let first = order.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(1.0);
            vm.global_sleep("sleep", &[Value::Num(-1.0)])?;
            first.borrow_mut().push(1);
            Ok(Value::Null)
        });
        let peer = order.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(1.0);
            peer.borrow_mut().push(2);
            Ok(Value::Null)
        });
        vm.time = 1.0;
        vm.tick_start = Instant::now() - std::time::Duration::from_secs(1);
        assert!(vm.run_scheduler());
        assert_eq!(order.borrow().as_slice(), &[2]);
        vm.time = 2.0;
        vm.tick_start = Instant::now();
        assert!(vm.run_scheduler());
        assert_eq!(order.borrow().as_slice(), &[2, 1]);
    }

    #[test]
    fn exhausted_tick_parks_negative_sleep_without_other_timers() {
        let mut vm = test_vm();
        let finished = Rc::new(Cell::new(false));
        let flag = finished.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(1.0);
            vm.global_sleep("sleep", &[Value::Num(-1.0)])?;
            flag.set(true);
            Ok(Value::Null)
        });
        vm.time = 1.0;
        vm.tick_start = Instant::now() - std::time::Duration::from_secs(1);
        assert!(!vm.run_scheduler());
        assert!(!finished.get());
        vm.tick_start = Instant::now();
        assert!(vm.run_scheduler());
        assert!(finished.get());
    }

    #[test]
    fn input_timer_admitted_between_slices_can_wake() {
        let mut vm = test_vm();
        let replied = Rc::new(Cell::new(false));
        let observed = replied.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(1.0);
            while !observed.get() {
                vm.global_sleep("sleep", &[Value::Num(-1.0)])?;
            }
            Ok(Value::Null)
        });
        vm.time = 1.0;
        let expired = Instant::now() - std::time::Duration::from_secs(1);
        vm.tick_start = expired;
        assert!(!vm.run_scheduler());
        let handler = replied.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(3.0);
            handler.set(true);
            Ok(Value::Null)
        });
        for _ in 0..5 {
            vm.tick_start = expired;
            assert!(vm.run_scheduler());
            vm.time += 1.0;
        }
        assert!(replied.get());
        assert!(vm.tasks.is_empty());
    }

    #[test]
    fn panic_discards_only_the_unwound_tasks_frames() {
        let mut vm = test_vm();

        // A different task is asleep with a frame on its coroutine stack.
        let survivor = Rc::new(Cell::new(0));
        let saved = survivor.clone();
        assert!(vm.run_task(move |vm| {
            let mut frame = Frame::new(Value::Null, Value::Null);
            saved.set(frame.id);
            vm.register_live_frame(&mut frame);
            assert!(vm.sleep_task(10.0));
            assert!(vm.has_live_frame(frame.id));
            vm.unregister_live_frame(frame.id);
            Ok(Value::Null)
        }).is_none());

        let doomed = Rc::new(Cell::new(0));
        let saved = doomed.clone();
        assert!(vm.run_task(move |vm| {
            let mut frame = Frame::new(Value::Null, Value::Null);
            saved.set(frame.id);
            vm.register_live_frame(&mut frame);
            assert!(vm.sleep_task(1.0));
            panic!("test task panic");
        }).is_none());
        assert!(vm.has_live_frame(doomed.get()));

        vm.time = 1.0;
        vm.run_scheduler();
        assert!(vm.has_live_frame(survivor.get()));
        assert!(!vm.has_live_frame(doomed.get()));

        vm.time = 10.0;
        vm.run_scheduler();
        assert!(vm.frame_stack.is_empty());
    }

    #[test]
    fn dropping_vm_unwinds_rooted_suspended_tasks_first() {
        let mut vm = test_vm();
        assert!(vm.run_task(|vm| {
            // This owned name is dropped by TemporaryRoots during the
            // coroutine's forced unwind; VM root storage must still be alive.
            vm.gc_push_root(Value::proc_ref(None, "suspended_root", true));
            assert!(vm.sleep_task(10.0));
            Ok(Value::Null)
        }).is_none());
        drop(vm);
    }

    #[test]
    fn panic_after_removing_yield_context_discards_frames() {
        let mut vm = test_vm();
        assert!(vm.run_task(move |vm| {
            let mut frame = Frame::new(Value::Null, Value::Null);
            vm.register_live_frame(&mut frame);
            // sleep_task removes its context before it parks the coroutine.
            let context = vm.yielders.pop().unwrap();
            vm.parked.insert(context.id, (1.0, Vec::new()));
            panic!("test panic before parking");
        }).is_some());
        assert!(vm.frame_stack.is_empty());
        assert!(vm.parked.is_empty());
    }

    #[test]
    fn inter_task_time_slicing_requeues_remaining_tasks_in_order() {
        let mut vm = test_vm();
        let order = Rc::new(std::cell::RefCell::new(Vec::new()));
        for id in 1..=3 {
            let log = order.clone();
            vm.top_level(move |vm| {
                vm.sleep_task(1.0);
                log.borrow_mut().push(id);
                Ok(Value::Null)
            });
        }
        vm.time = 1.0;
        vm.tick_start = Instant::now() - std::time::Duration::from_secs(1);
        assert!(vm.run_scheduler());
        assert_eq!(order.borrow().as_slice(), &[1]);
        assert_eq!(vm.tasks.len(), 2);

        vm.tick_start = Instant::now();
        assert!(vm.run_scheduler());
        assert_eq!(order.borrow().as_slice(), &[1, 2, 3]);
        assert!(vm.tasks.is_empty());
    }

    #[test]
    fn current_turn_shares_active_tick_start_after_first_tick() {
        let mut vm = test_vm();
        vm.tick_start = Instant::now() - std::time::Duration::from_millis(200);
        // Before tick_count > 0 (boot/tests), current_turn uses a fresh start.
        let before_tick = Rc::new(Cell::new(false));
        let flag = before_tick.clone();
        vm.top_level(move |vm| {
            flag.set(vm.negative_sleep_delay().is_none());
            Ok(Value::Null)
        });
        assert!(before_tick.get());

        // Once the tick loop has started, top_level shares vm.tick_start.
        vm.tick_count = 1;
        vm.tick_start = Instant::now() - std::time::Duration::from_millis(200);
        let during_tick = Rc::new(Cell::new(false));
        let flag = during_tick.clone();
        vm.top_level(move |vm| {
            flag.set(vm.negative_sleep_delay() == Some(0.0));
            Ok(Value::Null)
        });
        assert!(during_tick.get());
    }

    #[test]
    fn world_reboot_in_scheduler_with_peer_due_tasks_keeps_census_safe() {
        for bytecode in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("reboot_census.dme");
            std::fs::write(
                &dme,
                r#"
/datum/box
    var/list/items
    New()
        items = list("a", "b", "c")

/world/Del()
    var/datum/box/tmp = new()
    tmp = null

/world/proc/rebooter()
    var/datum/box/b = new()
    sleep(1)
    world.Reboot()

/world/proc/peer()
    var/datum/box/b = new()
    var/list/l = list(b)
    sleep(1)
    l.len = 0
"#,
            )
            .unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = bytecode;
            vm.boot(&[]).unwrap();

            let world = Value::Ref(vm.world);
            // Schedule rebooter first, then peer tasks all due on the exact same tick.
            let w1 = world.clone();
            vm.top_level(move |vm| vm.call_proc(w1, "rebooter", vec![], Value::Null));
            for _ in 0..4 {
                let wp = world.clone();
                vm.top_level(move |vm| vm.call_proc(wp, "peer", vec![], Value::Null));
            }
            assert_eq!(vm.tasks.len(), 5, "bytecode={bytecode}");
            assert!(!vm.frame_stack.is_empty(), "bytecode={bytecode}");

            // Advance clocks so all 5 tasks become due simultaneously on this tick.
            vm.clock_tick += 2;
            vm.time += 2.0;
            vm.tick_start = Instant::now();
            let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                vm.run_scheduler();
            }));
            match unwound {
                Err(p) if p.is::<crate::standby::WorldReboot>() => {}
                Err(p) => std::panic::resume_unwind(p),
                Ok(_) => panic!("expected WorldReboot unwind (bytecode={bytecode})"),
            }
            // Peer tasks that were sitting in `due` must remain alive in `vm.tasks`,
            // so `finish_world()` -> `world/Del()` -> `Census::new` never dereferences
            // an unmapped coroutine stack.
            assert_eq!(vm.tasks.len(), 4, "bytecode={bytecode}");
            vm.finish_world();
            // Force a fresh full GC census across `vm.frame_stack`.
            let datum_ty = vm.find_type("/datum").unwrap();
            let probe = vm.instantiate(datum_ty).unwrap();
            vm.gc_invalidate();
            vm.gc_queue_candidate(probe);
            vm.collect_garbage().unwrap();
            assert!(vm.obj(probe).is_none(), "bytecode={bytecode}");
        }
    }

    #[test]
    fn world_reboot_outside_task_unregisters_live_frame() {
        for bytecode in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("sync_reboot.dme");
            std::fs::write(
                &dme,
                r#"
/datum/holder
/world/proc/trigger()
    var/datum/holder/h = new()
    var/list/l = list(h)
    world.Reboot()
"#,
            )
            .unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = bytecode;
            vm.boot(&[]).unwrap();

            let world = Value::Ref(vm.world);
            let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = vm.call_proc(world, "trigger", vec![], Value::Null);
            }));
            assert!(
                matches!(unwound, Err(p) if p.is::<crate::standby::WorldReboot>()),
                "expected WorldReboot unwind (bytecode={bytecode})"
            );
            assert!(
                vm.frame_stack.is_empty(),
                "non-task LiveFrame must be unregistered on WorldReboot unwind (bytecode={bytecode})"
            );
            let datum_ty = vm.find_type("/datum").unwrap();
            let probe = vm.instantiate(datum_ty).unwrap();
            vm.gc_invalidate();
            vm.gc_queue_candidate(probe);
            vm.collect_garbage().unwrap();
            assert!(vm.obj(probe).is_none(), "bytecode={bytecode}");
        }
    }

    #[test]
    fn dropping_suspended_dm_task_unregisters_its_live_frames() {
        for bytecode in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("drop_task.dme");
            std::fs::write(
                &dme,
                r#"
/datum/holder
/world/proc/sleeper()
    var/datum/holder/h = new()
    var/list/l = list(h)
    sleep(10)
"#,
            )
            .unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = bytecode;
            vm.boot(&[]).unwrap();

            let world = Value::Ref(vm.world);
            vm.top_level(move |vm| vm.call_proc(world, "sleeper", vec![], Value::Null));
            assert_eq!(vm.tasks.len(), 1, "bytecode={bytecode}");
            assert!(!vm.frame_stack.is_empty(), "bytecode={bytecode}");

            // Drop the suspended coroutine directly (triggers corosensei ForcedUnwind).
            let task = vm.tasks.pop().unwrap();
            drop(task);
            assert!(
                vm.frame_stack.is_empty(),
                "ForcedUnwind must remove suspended task's LiveFrames (bytecode={bytecode})"
            );
            let datum_ty = vm.find_type("/datum").unwrap();
            let probe = vm.instantiate(datum_ty).unwrap();
            vm.gc_invalidate();
            vm.gc_queue_candidate(probe);
            vm.collect_garbage().unwrap();
            assert!(vm.obj(probe).is_none(), "bytecode={bytecode}");
        }
    }

    #[test]
    fn same_tick_work_survives_heartbeat_continuation_slice() {
        let mut vm = test_vm();
        let log = Rc::new(std::cell::RefCell::new(Vec::new()));

        let log1 = log.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(1.0);
            // Queue a same-tick sleep(0) helper during Slice 1.
            let log_helper = log1.clone();
            assert!(vm.run_task(move |vm| {
                vm.global_sleep("sleep", &[Value::Num(0.0)])?;
                log_helper.borrow_mut().push(("slice1_sleep0", vm.time));
                Ok(Value::Null)
            }).is_none());
            // Hit over-budget sleep(-1) with OnBudget::Heartbeat -> pauses for Slice 2.
            vm.global_sleep("sleep", &[Value::Num(-1.0)])?;
            log1.borrow_mut().push(("resumed_slice2", vm.time));
            Ok(Value::Null)
        });

        vm.time = 1.0;
        vm.tick_start = Instant::now() - std::time::Duration::from_secs(1);
        assert!(!vm.run_scheduler(), "Slice 1 must suspend on heartbeat");
        assert!(vm.continuing_pass());
        assert_eq!(vm.same_tick_tasks.len(), 1);
        assert!(log.borrow().is_empty());

        // Inter-slice input admitted while continuing_pass() is true queues another sleep(0).
        let log2 = log.clone();
        vm.top_level(move |vm| {
            vm.global_sleep("sleep", &[Value::Num(0.0)])?;
            log2.borrow_mut().push(("interslice_sleep0", vm.time));
            Ok(Value::Null)
        });
        assert_eq!(vm.same_tick_tasks.len(), 2);

        // Slice 2 runs with fresh budget: finishes resumed task, then drains BOTH same-tick tasks
        // at the exact same vm.time in FIFO order.
        vm.tick_start = Instant::now();
        assert!(vm.run_scheduler(), "Slice 2 must finish the tick");
        assert!(!vm.continuing_pass());
        assert!(vm.same_tick_tasks.is_empty());
        assert_eq!(
            log.borrow().as_slice(),
            &[("resumed_slice2", 1.0), ("slice1_sleep0", 1.0), ("interslice_sleep0", 1.0)]
        );
    }

    #[test]
    fn over_budget_negative_sleep_under_fast_init_does_not_ping_pong() {
        let mut vm = test_vm();
        vm.set_fast_init_tick_budget_scale(4.0);

        // 1. At 200ms elapsed (above unscaled 100ms tick_lag, below 4x 400ms scaled budget),
        // negative_sleep_delay() must NOT spuriously yield.
        let yielded_mid = Rc::new(Cell::new(true));
        let ym = yielded_mid.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(1.0);
            ym.set(vm.negative_sleep_delay().is_some());
            Ok(Value::Null)
        });
        vm.time = 1.0;
        vm.tick_start = Instant::now() - std::time::Duration::from_millis(200);
        assert!(vm.run_scheduler());
        assert!(!yielded_mid.get(), "200ms is within 4x fast_init budget (400ms)");

        // 2. Over the scaled 4x tick budget (> 400ms) with a peer waiting:
        // OnBudget::Yield sleep(-1) must defer to self.tasks (next tick) and
        // NOT enter same_tick_tasks or ping-pong across extra passes.
        let hits = Rc::new(Cell::new([0usize; 2]));
        let h0 = hits.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(1.0);
            loop {
                let mut c = h0.get();
                c[0] += 1;
                h0.set(c);
                vm.global_sleep("sleep", &[Value::Num(-1.0)])?;
            }
        });
        let h1 = hits.clone();
        vm.top_level(move |vm| {
            vm.sleep_task(1.0);
            let mut c = h1.get();
            c[1] += 1;
            h1.set(c);
            Ok(Value::Null)
        });
        vm.time = 2.0;
        vm.tick_start = Instant::now() - std::time::Duration::from_secs(1);
        assert!(vm.run_scheduler());
        assert_eq!(hits.get(), [1, 1]);
        assert!(vm.same_tick_tasks.is_empty());
        assert_eq!(vm.tasks.len(), 1);
    }

    #[test]
    fn world_tick_drains_same_tick_work_before_advancing_time() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world_tick_same.dme");
        std::fs::write(&dme, r#"
/world/tick_lag = 2
/world/Tick()
    world.log << "tick start @[world.time]"
    spawn(0)
        world.log << "tick s1 @[world.time]"
        spawn(0)
            world.log << "tick s2 @[world.time]"
    sleep(0)
    world.log << "tick after sleep0 @[world.time]"
"#).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();

            vm.tick_start = Instant::now();
            vm.tick();
            assert_eq!(vm.time, 2.0);
            assert_eq!(
                vm.log_sink.take().unwrap().into_inner(),
                [
                    "tick start @0",
                    "tick s1 @0",
                    "tick after sleep0 @0",
                    "tick s2 @0",
                ]
            );
        }
    }

    #[test]
    fn a_try_catches_errors_of_waitfor_calls_until_they_sleep() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        let src = r#"
/world/Error(exception/e)
    world.log << "handler [e.name]"
/proc/fails()
    set waitfor = 0
    CRASH("bang")
/proc/nested()
    set waitfor = 0
    fails()
    world.log << "nested goes on"
/proc/sleeps()
    set waitfor = 0
    sleep(1)
    fails()
    world.log << "sleeps goes on"
/proc/spawns()
    set waitfor = 0
    spawn(-1)
        fails()
        world.log << "block goes on"
/world/New()
    try
        spawns()
        sleeps()
        nested()
        world.log << "not here"
    catch(var/exception/e)
        world.log << "caught [e.name]"
"#;
        std::fs::write(&dme, src).unwrap();
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            for _ in 0..3 {
                vm.tick_start = Instant::now();
                vm.tick();
            }
            assert_eq!(
                vm.log_sink.take().unwrap().into_inner(),
                ["handler bang", "block goes on", "caught bang", "handler bang", "sleeps goes on"],
                "compiled {compiled}"
            );
            assert!(!vm.outer_try);
        }
    }
}
