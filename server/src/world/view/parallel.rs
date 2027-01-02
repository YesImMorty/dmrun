//! Optional multi-core parallel view fanout (`DMRUN_VIEW_THREADS`).
//!
//! Architecture:
//! - Single-core / small-crowd fast path (`threads == 1`, single-CPU affinity,
//!   early single-client observer views, or `< 4` browser clients): executes
//!   directly on the main thread with zero thread-pool creation or dispatch.
//! - Multi-core parallel path (`threads >= 2` and `>= 4` browser clients):
//!   - Pre-Phase: batches distinct LOS cache misses and computes
//!     `visual_visibility` / `ray_box_visibility_soft` in parallel across cores.
//!   - Phase 1 (main thread): builds/reuses immutable `Handle` (`Rc<Row>`) rows,
//!     filters private images/edge guards/HUD, and stages unchanged-skipped jobs.
//!   - Phase 2 (Rayon parallel): executes delta diffing, pose deltas, order-run
//!     compression, reindexing, lock-free appearance/layer dictionary encoding,
//!     and `with_eye` JSON assembly across `N` dedicated workers.
//!   - Phase 3 (main thread): commits snapshot state and enqueues finished wire
//!     buffers to each client's outbound sink in deterministic order.
use std::sync::OnceLock;

use rayon::prelude::*;

use super::*;
use rows::{HandleSlice, PatchSlice, PoseDelta, WireRef, WireSeq};

#[cfg(test)]
thread_local! {
    static TEST_VIEW_THREADS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn set_test_view_threads(threads: Option<usize>) {
    TEST_VIEW_THREADS.with(|c| c.set(threads));
}

#[cfg(target_os = "linux")]
fn effective_cpu_count() -> usize {
    // SAFETY: zero-initialized cpu_set_t passed to sched_getaffinity for pid 0 (self).
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) == 0 {
            let count = libc::CPU_COUNT(&set);
            if count > 0 {
                return count as usize;
            }
        }
    }
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

#[cfg(not(target_os = "linux"))]
fn effective_cpu_count() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

fn parse_view_threads_env() -> usize {
    let cpus = effective_cpu_count();
    if cpus <= 1 {
        return 1;
    }
    let raw = crate::settings::env_var("DMRUN_VIEW_THREADS").ok();
    match raw.as_deref().map(str::trim) {
        None | Some("") => cpus.min(16),
        Some(v) if v.eq_ignore_ascii_case("auto") => cpus.min(16),
        Some("0" | "1") => 1,
        Some(v) => match v.parse::<usize>() {
            Ok(n) if n >= 2 => n.min(32),
            Ok(_) => 1,
            Err(_) => cpus.min(16),
        },
    }
}

/// Active worker count for view fanout. Cached once per process; tests can
/// override per-thread without touching environment variables.
#[inline]
pub(super) fn view_threads() -> usize {
    #[cfg(test)]
    if let Some(n) = TEST_VIEW_THREADS.with(|c| c.get()) {
        return n.max(1);
    }
    static THREADS: OnceLock<usize> = OnceLock::new();
    *THREADS.get_or_init(parse_view_threads_env)
}

// Production selects one size per process. Tests can request different
// sizes concurrently without tearing down another pass's pool.
pub(super) fn pool(threads: usize) -> Option<&'static rayon::ThreadPool> {
    static POOLS: [OnceLock<Option<rayon::ThreadPool>>; 33] = [const { OnceLock::new() }; 33];
    if threads <= 1 { return None; }
    POOLS.get(threads)?.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("dmrun-view-{i}"))
            .build()
            .ok()
    }).as_ref()
}

/// One distinct LOS visibility computation that missed `LOS_CACHE`.
pub(super) struct LosJob {
    pub kind: LosJobKind,
    pub clear: Box<[u8]>,
    pub turf_opaque_raw: Box<[u8]>,
    pub rx: i32,
    pub ry: i32,
    pub need_opaque: bool,
    pub seen: Vec<bool>,
    pub base_seen: Option<Vec<bool>>,
    pub opaque: Option<Vec<bool>>,
    pub turf_opaque: Option<Vec<bool>>,
}

pub(super) type RayKey = (i32, i32, i32, i32, i32, i32, i32, i32, i32);

pub(super) enum LosJobKind {
    Visual((i32, i32, i32, i32, i32)),
    Ray {
        key: RayKey,
        base_key: RayKey,
        base_disk: Option<(f32, f32, f32)>,
        prev_disks: Vec<(f32, f32, f32)>,
        cached_base: Option<Vec<bool>>,
    },
}

impl LosJob {
    pub(super) fn compute(&mut self) {
        match &mut self.kind {
            LosJobKind::Visual(_) => {
                self.seen = crate::world::stock_visibility::visual_visibility(&self.clear, self.rx, self.ry);
            }
            LosJobKind::Ray { key, base_key, base_disk, prev_disks, cached_base } => {
                if let Some(mut base) = cached_base.take() {
                    crate::world::stock_visibility::ray_box_visibility_soft_extend(
                        &mut base,
                        &self.clear,
                        self.rx,
                        self.ry,
                        prev_disks,
                    );
                    self.seen = base;
                } else {
                    let base = match *base_disk {
                        Some(disk) => crate::world::stock_visibility::ray_box_visibility_soft(
                            &self.clear,
                            self.rx,
                            self.ry,
                            &[disk],
                        ),
                        None => crate::world::stock_visibility::visual_visibility(&self.clear, self.rx, self.ry),
                    };
                    if prev_disks.is_empty() || *key == *base_key {
                        self.seen = base;
                    } else {
                        let mut extended = base.clone();
                        crate::world::stock_visibility::ray_box_visibility_soft_extend(
                            &mut extended,
                            &self.clear,
                            self.rx,
                            self.ry,
                            prev_disks,
                        );
                        self.base_seen = Some(base);
                        self.seen = extended;
                    }
                }
                let retain_corners = |seen: &mut [bool]| {
                    crate::world::stock_visibility::retain_wall_corners(
                        seen, &self.clear, &self.turf_opaque_raw, self.rx, self.ry,
                    );
                };
                retain_corners(&mut self.seen);
                if let Some(base) = &mut self.base_seen {
                    retain_corners(base);
                }
            }
        }
        if self.need_opaque {
            self.opaque = Some(crate::world::stock_visibility::clear_to_opaque(&self.clear));
            self.turf_opaque = Some(self.turf_opaque_raw.iter().map(|&b| b != 0).collect());
        }
    }
}

#[cfg(test)]
pub(super) fn run_los_jobs(pool: &rayon::ThreadPool, jobs: &mut [LosJob]) {
    if jobs.len() >= 2 {
        pool.install(|| {
            jobs.par_iter_mut().for_each(LosJob::compute);
        });
    } else {
        for job in jobs {
            job.compute();
        }
    }
}

/// Compact read-only snapshot of one `client.images` entry, valid while `client.images`
/// has not mutated and `img.vars.rev()` matches `img_rev`.
///
/// Filtering reads only plain fields on `Obj` (`birth`, `kind`, `loc`, `has_vis_locs`,
/// `xyz`, `vars.rev()`) and never touches `VarLayout::hints` or any `RefCell`, making it
/// both fast on 1 thread and completely data-race-free across Rayon workers.
#[derive(Clone, Copy)]
pub(super) struct CachedClientImage {
    pub img: ObjId,
    pub img_birth: ObjId,
    pub img_rev: u32,
    pub loc: ObjId,
    pub loc_birth: ObjId,
    pub loc_rev: u32,
    /// Bit 0: `img.invisibility > 100.0`
    /// Bit 1: `loc_has_own_screen_loc` (turf: `get_own_sym(SCREEN_LOC).is_some()`,
    ///        movable: `matches!(get_own_sym(SCREEN_LOC), Some(Text(t)) if !t.is_empty())`)
    /// Bit 2: `loc_has_any_screen_loc` (movable: `matches!(get_sym(SCREEN_LOC), Some(Text(t)) if !t.is_empty())`)
    pub flags: u8,
}

impl CachedClientImage {
    pub const FLAG_ABSTRACT_INVIS: u8 = 1 << 0;
    pub const FLAG_OWN_SCREEN_LOC: u8 = 1 << 1;
    pub const FLAG_ANY_SCREEN_LOC: u8 = 1 << 2;
}

/// Exact-order result element from read-only `client.images` spatial pre-filtering.
#[derive(Clone, Copy)]
pub(super) enum ImageFilterItem {
    Kept { img: ObjId, loc: ObjId, has_vis_locs: bool },
    NeedsRefresh(usize),
}

/// Strict read-only spatial filter over `CachedClientImage` entries.
/// Emits `ImageFilterItem`s in exact original list order without ever touching `VarLayout`.
#[allow(clippy::too_many_arguments)]
pub(super) fn filter_cached_images_readonly(
    vm: &Vm,
    entries: &[CachedClientImage],
    z: i32,
    left: i32,
    right: i32,
    bottom: i32,
    top: i32,
    has_multi_world: bool,
    out: &mut Vec<ImageFilterItem>,
) {
    out.clear();
    let x_lo = left - 1;
    let x_hi = right + 1;
    let y_lo = bottom - 1;
    let y_hi = top + 1;
    for (idx, e) in entries.iter().enumerate() {
        let Some(img_obj) = vm.obj(e.img) else {
            continue;
        };
        if img_obj.birth != e.img_birth || img_obj.vars.rev() != e.img_rev {
            out.push(ImageFilterItem::NeedsRefresh(idx));
            continue;
        }
        if (e.flags & CachedClientImage::FLAG_ABSTRACT_INVIS) != 0 || e.loc.0 == 0 {
            continue;
        }
        let Some(loc_obj) = vm.obj(e.loc) else {
            continue;
        };
        if loc_obj.birth != e.loc_birth {
            out.push(ImageFilterItem::NeedsRefresh(idx));
            continue;
        }
        let has_vis_locs = loc_obj.has_vis_locs;
        match loc_obj.kind {
            Kind::Turf => {
                if (e.flags & CachedClientImage::FLAG_OWN_SCREEN_LOC) == 0 {
                    let (lx, ly, lz) = loc_obj.xyz;
                    if lz != z || lx < x_lo || lx > x_hi || ly < y_lo || ly > y_hi {
                        if loc_obj.vars.rev() == e.loc_rev {
                            continue;
                        }
                        out.push(ImageFilterItem::NeedsRefresh(idx));
                        continue;
                    }
                } else if loc_obj.vars.rev() != e.loc_rev {
                    out.push(ImageFilterItem::NeedsRefresh(idx));
                    continue;
                }
            }
            k if k.is_movable() => {
                if !has_vis_locs {
                    match loc_obj.loc.and_then(|lid| vm.obj(lid)) {
                        Some(parent) if parent.kind == Kind::Turf => {
                            let (lx, ly, lz) = parent.xyz;
                            let out_of_rect = lz != z
                                || ((lx < x_lo || lx > x_hi || ly < y_lo || ly > y_hi)
                                    && (!has_multi_world || !vm.ext.bound_locs.contains_key(&e.loc)));
                            if out_of_rect {
                                if loc_obj.vars.rev() != e.loc_rev {
                                    out.push(ImageFilterItem::NeedsRefresh(idx));
                                    continue;
                                }
                                if (e.flags & CachedClientImage::FLAG_OWN_SCREEN_LOC) == 0 {
                                    continue;
                                }
                            }
                        }
                        _ => {
                            if loc_obj.vars.rev() != e.loc_rev {
                                out.push(ImageFilterItem::NeedsRefresh(idx));
                                continue;
                            }
                            if (e.flags & CachedClientImage::FLAG_ANY_SCREEN_LOC) == 0 {
                                continue;
                            }
                        }
                    }
                }
            }
            _ => {
                if !has_vis_locs {
                    continue;
                }
            }
        }
        out.push(ImageFilterItem::Kept {
            img: e.img,
            loc: e.loc,
            has_vis_locs,
        });
    }
}

/// Self-contained per-client `client.images` spatial pre-filter job for Pre-Phase workers.
pub(super) struct ImageFilterJob {
    pub client_idx: usize,
    entries_ptr: *const CachedClientImage,
    entries_len: usize,
    pub z: i32,
    pub left: i32,
    pub right: i32,
    pub bottom: i32,
    pub top: i32,
    pub has_multi_world: bool,
    pub items: Vec<ImageFilterItem>,
}

// SAFETY: `entries_ptr` points into a `ClientImagesWatch::entries` slice owned by
// `ClientConn::last_snapshot` on the main thread, which remains live and immutable
// for the entire synchronous `pool.install` call.
unsafe impl Send for ImageFilterJob {}
unsafe impl Sync for ImageFilterJob {}

impl ImageFilterJob {
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub(super) fn new(
        client_idx: usize,
        entries: &[CachedClientImage],
        z: i32,
        left: i32,
        right: i32,
        bottom: i32,
        top: i32,
        has_multi_world: bool,
        reuse_buf: Vec<ImageFilterItem>,
    ) -> Self {
        Self {
            client_idx,
            entries_ptr: entries.as_ptr(),
            entries_len: entries.len(),
            z,
            left,
            right,
            bottom,
            top,
            has_multi_world,
            items: reuse_buf,
        }
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.entries_len
    }

    #[inline]
    unsafe fn run(&mut self, vm: &Vm) {
        let entries = std::slice::from_raw_parts(self.entries_ptr, self.entries_len);
        filter_cached_images_readonly(
            vm,
            entries,
            self.z,
            self.left,
            self.right,
            self.bottom,
            self.top,
            self.has_multi_world,
            &mut self.items,
        );
    }
}

struct SyncPtr<T>(*const T);

impl<T> Clone for SyncPtr<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for SyncPtr<T> {}

// SAFETY: Scoped strictly to synchronous `pool.install` while the main thread keeps the
// target live & immutable and workers only read race-free non-interior-mutable fields.
unsafe impl<T> Send for SyncPtr<T> {}
unsafe impl<T> Sync for SyncPtr<T> {}

impl<T> SyncPtr<T> {
    #[inline]
    unsafe fn as_ref<'a>(&self) -> &'a T {
        &*self.0
    }
}

thread_local! {
    static PREVAL_SCRATCH: std::cell::RefCell<Vec<proof::Input>> = Default::default();
}

/// Execute LOS misses, chunk cross-pass validation + dirty-tile discovery, and
/// `client.images` spatial pre-filtering concurrently inside a single `pool.install`.
///
/// SAFETY: `vm` and `multi_turfs` must remain completely immutable on the main thread for
/// the duration of this call, and all raw slice pointers inside `chunk_jobs` and
/// `image_jobs` must remain live and immutable until this function returns.
pub(super) unsafe fn run_prephase_jobs(
    pool: &rayon::ThreadPool,
    vm: &Vm,
    multi_turfs: &crate::fast::HashSet<ObjId>,
    los_jobs: &mut [LosJob],
    chunk_jobs: &mut [chunk_fanout::ChunkPrevalJob],
    image_jobs: &mut [ImageFilterJob],
) {
    let total_imgs: usize = image_jobs.iter().map(ImageFilterJob::len).sum();
    if los_jobs.len() < 2 && chunk_jobs.len() < 4 && total_imgs < 512 {
        for job in los_jobs {
            job.compute();
        }
        PREVAL_SCRATCH.with_borrow_mut(|scratch| {
            for job in chunk_jobs {
                job.run(vm, multi_turfs, scratch);
            }
        });
        for job in image_jobs {
            job.run(vm);
        }
        return;
    }

    let vm_ptr = SyncPtr(vm as *const Vm);
    let mt_ptr = SyncPtr(multi_turfs as *const crate::fast::HashSet<ObjId>);
    let run_chunks = || {
        if chunk_jobs.len() >= 4 {
            let batch = chunk_jobs
                .len()
                .div_ceil(pool.current_num_threads() * 4)
                .clamp(1, 8);
            chunk_jobs.par_chunks_mut(batch).for_each(|slice| {
                PREVAL_SCRATCH.with_borrow_mut(|scratch| {
                    let vm = vm_ptr.as_ref();
                    let mt = mt_ptr.as_ref();
                    for job in slice {
                        job.run(vm, mt, scratch);
                    }
                });
            });
        } else {
            PREVAL_SCRATCH.with_borrow_mut(|scratch| {
                let vm = vm_ptr.as_ref();
                let mt = mt_ptr.as_ref();
                for job in chunk_jobs {
                    job.run(vm, mt, scratch);
                }
            });
        }
    };
    let los_empty = los_jobs.is_empty();
    let images_empty = image_jobs.is_empty();
    let run_images = || {
        if image_jobs.len() >= 2 && total_imgs >= 512 {
            image_jobs.par_iter_mut().for_each(|job| {
                let vm = vm_ptr.as_ref();
                job.run(vm);
            });
        } else {
            let vm = vm_ptr.as_ref();
            for job in image_jobs {
                job.run(vm);
            }
        }
    };
    let run_los = || {
        if los_jobs.len() >= 2 {
            los_jobs.par_iter_mut().for_each(LosJob::compute);
        } else {
            for job in los_jobs {
                job.compute();
            }
        }
    };
    pool.install(|| {
        if los_empty && images_empty {
            run_chunks();
        } else if los_empty {
            rayon::join(run_chunks, run_images);
        } else if images_empty {
            rayon::join(run_los, run_chunks);
        } else {
            rayon::join(run_los, || {
                rayon::join(run_chunks, run_images);
            });
        }
    });
}

/// Borrowed read-only bool slice for `sight_shade` / `sight_opaque` during Phase 2.
#[derive(Clone, Copy)]
pub(super) struct BoolSlice {
    ptr: *const bool,
    len: usize,
}

// SAFETY: Points into `Rc<[bool]>` kept alive & immutable in `MainCommit` on the
// main thread for the entire synchronous Phase 2 pass.
unsafe impl Send for BoolSlice {}
unsafe impl Sync for BoolSlice {}

impl BoolSlice {
    #[inline]
    pub(super) fn from_rc(rc: &Option<Rc<[bool]>>) -> Option<Self> {
        rc.as_ref().map(|s| Self { ptr: s.as_ptr(), len: s.len() })
    }

    #[inline]
    pub(super) unsafe fn as_slice<'a>(self) -> &'a [bool] {
        std::slice::from_raw_parts(self.ptr, self.len)
    }
}

/// Main-thread state pinned across Phase 2 and committed in Phase 3.
pub(super) struct MainCommit<T> {
    pub client: ObjId,
    pub snap: ViewSnapshot,
    pub incoming_atoms: Vec<Handle>,
    pub atom_patches: Vec<(usize, Handle)>,
    pub incoming_screen: Vec<Handle>,
    pub screen_patches: Vec<(usize, Handle)>,
    pub same_atoms: bool,
    pub same_screen: bool,
    pub transport: T,
    pub moving: bool,
    pub measure_start: Option<Instant>,
    pub early_dedup: Option<EarlyDedupState>,
}

/// Encoded per-client output produced by Phase 2 workers.
pub(super) enum Phase2Output {
    Text(bool, String),
    Binary(bool, Vec<u8>),
    Ss14(Box<crate::net::Ss14ViewPacket>),
}

#[derive(Default)]
struct EncodeScratch {
    changed_atoms: Vec<WireRef>,
    changed_screen: Vec<WireRef>,
    pose_deltas: Vec<PoseDelta>,
    atom_runs: String,
    screen_runs: String,
}

thread_local! {
    static ENCODE_SCRATCH: std::cell::RefCell<EncodeScratch> = Default::default();
}

#[derive(Default)]
pub(super) struct RowBuffers {
    pub atoms: Vec<Handle>,
    pub atom_patches: Vec<(usize, Handle)>,
    pub screen: Vec<Handle>,
    pub screen_patches: Vec<(usize, Handle)>,
}

/// Self-contained per-client encoding job executed in parallel on Phase 2 workers.
#[repr(align(64))]
pub(super) struct Phase2Job {
    // Read-only borrowed slices pointing into `MainCommit` (pinned on main thread).
    pub old_atoms: HandleSlice,
    pub incoming_atoms: HandleSlice,
    pub atom_patches: PatchSlice,
    pub old_screen: HandleSlice,
    pub incoming_screen: HandleSlice,
    pub screen_patches: PatchSlice,
    pub sight_shade: Option<BoolSlice>,
    pub sight_opaque: Option<BoolSlice>,
    pub sight_turf_opaque: Option<BoolSlice>,

    // Owned client state moved in for Phase 2 and moved back in Phase 3.
    pub atom_index: HashMap<ObjId, usize>,
    pub screen_index: HashMap<ObjId, usize>,
    pub known_appearances: dictionary::SlotTable,
    pub known_layers: dictionary::SlotTable,
    pub binary_seq: u32,
    pub edge_guard: crate::fast::HashSet<ObjId>,
    pub edge_forget: Vec<(i32, i32)>,
    pub trace_move: Option<crate::world::move_trace::TraceMove>,
    pub ext2: Option<std::sync::Arc<dmrun_protocol::binary_view::ViewExtras>>,
    pub client_anim: Option<String>,

    // Flags & parameters.
    pub same_atoms: bool,
    pub same_screen: bool,
    pub first: bool,
    pub delta_enabled: bool,
    pub compact: bool,
    pub runs: bool,
    pub layer_cache: bool,
    pub send_poses: bool,
    pub ss14: bool,
    pub old_header_tl: u32,
    pub view_binary: bool,
    pub supports_sight_turf: bool,
    pub ws_deflate: bool,
    pub icon_size: (u16, u16),
    pub force_send: bool,
    pub header: Header,
    pub old_eye: Option<Eye>,
    pub eye_state: Eye,
    pub mount: Option<ObjId>,
    pub time: Option<f32>,
    pub sight_flags: i32,

    pub atom_order: dmrun_protocol::binary_view::OrderUpdate,
    pub screen_order: dmrun_protocol::binary_view::OrderUpdate,
    pub output: Option<Phase2Output>,
}

impl Phase2Job {
    /// Execute diffing, order-run encoding, dictionary compression, and final
    /// wire assembly (JSON `with_eye` or canonical `DMRB` v1 binary packet).
    ///
    /// SAFETY: All borrowed `HandleSlice`/`PatchSlice`/`BoolSlice` pointers must
    /// remain live and immutable for the duration of this call (guaranteed by
    /// `MainCommit` remaining untouched on the main thread during `pool.install`).
    unsafe fn execute(&mut self, dict: &dictionary::Dictionary, scratch: &mut EncodeScratch) {
        scratch.atom_runs.clear();
        scratch.screen_runs.clear();
        scratch.pose_deltas.clear();
        let compact_delta = self.runs && !self.first && self.delta_enabled;
        let ss14_delta = self.ss14 && !self.first && self.delta_enabled;
        let pose_mode = if !self.send_poses {
            rows::PoseMode::None
        } else if self.ss14 {
            rows::PoseMode::Ss14 { tl_unchanged: self.old_header_tl == self.header.tl }
        } else {
            rows::PoseMode::Browser
        };
        let mut removed_atoms = Vec::new();
        let mut removed_screen = Vec::new();
        let (atoms_changed, _, atoms_seq) = if self.same_atoms {
            self.atom_order = dmrun_protocol::binary_view::OrderUpdate::Unchanged;
            (false, false, WireSeq::Slice(self.old_atoms))
        } else {
            rows::update_wire(
                self.old_atoms,
                &mut self.atom_index,
                self.incoming_atoms,
                self.atom_patches,
                &mut scratch.changed_atoms,
                (!self.view_binary && !self.ss14 && compact_delta).then_some(&mut scratch.atom_runs),
                (self.view_binary && compact_delta).then_some(&mut self.atom_order),
                self.send_poses.then_some(&mut scratch.pose_deltas),
                pose_mode,
                ss14_delta.then_some(&mut removed_atoms),
            )
        };

        let (screen_changed, _, screen_seq) = if self.same_screen {
            self.screen_order = dmrun_protocol::binary_view::OrderUpdate::Unchanged;
            (false, false, WireSeq::Slice(self.old_screen))
        } else {
            rows::update_wire(
                self.old_screen,
                &mut self.screen_index,
                self.incoming_screen,
                self.screen_patches,
                &mut scratch.changed_screen,
                (!self.view_binary && !self.ss14 && compact_delta).then_some(&mut scratch.screen_runs),
                (self.view_binary && compact_delta).then_some(&mut self.screen_order),
                None,
                rows::PoseMode::None,
                ss14_delta.then_some(&mut removed_screen),
            )
        };

        if !self.same_atoms {
            self.eye_state.mount = self
                .mount
                .filter(|id| self.atom_index.contains_key(id) && !self.edge_guard.contains(id));
        }
        let eye_changed = self.old_eye != Some(self.eye_state);

        if !(self.force_send || eye_changed || atoms_changed || screen_changed) {
            self.output = None;
            return;
        }

        let changes = (self.delta_enabled && !self.first)
            .then_some((scratch.changed_atoms.as_slice(), scratch.changed_screen.as_slice()));

        if self.ss14 {
            let pkt = rows::encode_ss14_wire(
                self.header,
                self.eye_state,
                self.time,
                self.sight_flags,
                atoms_seq,
                screen_seq,
                changes,
                if self.send_poses { &scratch.pose_deltas } else { &[] },
                std::mem::take(&mut self.edge_forget),
                removed_atoms,
                removed_screen,
            );
            self.output = Some(Phase2Output::Ss14(pkt));
            return;
        }

        let shade = self.sight_shade.map(|s| s.as_slice());
        let opaque = self.sight_opaque.map(|s| s.as_slice());
        let turf_opaque = self.sight_turf_opaque.map(|s| s.as_slice());

        if self.view_binary {
            let is_delta = changes.is_some();
            let mut bin_state = binary_wire::BinaryClientState {
                seq: self.binary_seq,
                known_appearances: std::mem::take(&mut self.known_appearances),
                known_layers: std::mem::take(&mut self.known_layers),
            };
            let opts = if self.ws_deflate {
                dmrun_protocol::binary_view::EncodeOptions::raw()
            } else {
                dmrun_protocol::binary_view::EncodeOptions::auto_deflate(256)
            };
            let trace_move = self.trace_move.take();
            let bytes = binary_wire::encode_wire_binary_with_anim(
                self.header,
                self.icon_size,
                atoms_seq,
                screen_seq,
                changes,
                std::mem::take(&mut self.atom_order),
                std::mem::take(&mut self.screen_order),
                if self.send_poses { &scratch.pose_deltas } else { &[] },
                binary_wire::BinaryViewExtras {
                    ext2:self.ext2.as_deref(),
                    eye: self.eye_state,
                    time: self.time,
                    edge_guard: &self.edge_guard,
                    edge_forget: &self.edge_forget,
                    sight_shade: shade,
                    sight_opaque: opaque,
                    sight_turf_opaque: self.supports_sight_turf.then_some(turf_opaque).flatten(),
                    sight_flags: self.sight_flags,
                    trace_move: trace_move.as_ref(),
                    compact_dict: self.compact,
                },
                self.client_anim.as_deref(),
                dict,
                &mut bin_state,
                opts,
            );
            self.binary_seq = bin_state.seq;
            self.known_appearances = bin_state.known_appearances;
            self.known_layers = bin_state.known_layers;
            self.output = Some(Phase2Output::Binary(is_delta, bytes));
            return;
        }

        let (is_delta, outgoing) = if self.compact {
            (
                changes.is_some(),
                rows::encode_wire(
                    self.header,
                    atoms_seq,
                    screen_seq,
                    changes,
                    Some(rows::CompactView {
                        table: dict,
                        known: &mut self.known_appearances,
                        layers: self.layer_cache.then_some(&mut self.known_layers),
                        runs: self.runs.then_some((&scratch.atom_runs, &scratch.screen_runs)),
                        poses: (self.send_poses && !scratch.pose_deltas.is_empty())
                            .then_some(scratch.pose_deltas.as_slice()),
                    }),
                ),
            )
        } else {
            let delta = changes
                .map(|ch| rows::encode_wire(self.header, atoms_seq, screen_seq, Some(ch), None))
                .filter(|d| atoms_seq.delta_is_smaller(screen_seq, d.len()));
            match delta {
                Some(delta) => (true, delta),
                None => (false, rows::encode_wire(self.header, atoms_seq, screen_seq, None, None)),
            }
        };

        let packet = with_eye_anim(
            outgoing,
            self.eye_state,
            self.time,
            &self.edge_guard,
            &self.edge_forget,
            shade,
            opaque,
            turf_opaque,
            self.sight_flags,
            self.trace_move.take(),
            self.client_anim.as_deref(),
        );
        self.output = Some(Phase2Output::Text(is_delta, super::append_ext2(packet,self.ext2.as_deref())));
    }
}

pub(super) unsafe fn run_encode_jobs(
    pool: &rayon::ThreadPool,
    dict: &dictionary::Dictionary,
    jobs: &mut [Phase2Job],
    min_parallel: usize,
) {
    let encode = |chunk: &mut [Phase2Job]| {
        ENCODE_SCRATCH.with_borrow_mut(|scratch| {
            for job in chunk {
                job.execute(dict, scratch);
                // WireRefs may only live within this synchronous batch.
                scratch.changed_atoms.clear();
                scratch.changed_screen.clear();
            }
        });
    };
    if jobs.len() < min_parallel {
        encode(jobs);
    } else {
        let batch = jobs.len().div_ceil(pool.current_num_threads() * 4).clamp(1, 16);
        pool.install(|| jobs.par_chunks_mut(batch).for_each(encode));
    }
}
