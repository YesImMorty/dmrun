//! Evidence for reusing a row across passes. A VarStore revision alone cannot
//! describe aliased lists, children, external animation tracks or replaced turfs.
use super::*;
use crate::appearance::{AppearanceDir, APPEARANCE_VAR_SYMS, FILTER_FIELDS, MAX_DEPTH, MAX_LAYERS, VIS_HIDE};

fn appearance_field(k: Sym) -> bool {
    ((sym::ICON.0..=sym::UNDERLAYS.0).contains(&k.0)
        && !matches!(k, sym::NAME | sym::DESC | sym::SCREEN_LOC | sym::GENDER | sym::SUFFIX))
        || matches!(k, sym::STEP_X | sym::STEP_Y | sym::FILTERS | sym::PARTICLES | sym::VIS_CONTENTS)
}

fn scalar(v: &Value) -> bool {
    matches!(v, Value::Null | Value::Num(_) | Value::Text(_) | Value::Resource(_))
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Stamp {
    birth: ObjId,
    revision: u32,
    dir: AppearanceDir,
    area_id: u32,
    area_rev: u32,
}

impl Stamp {
    pub(super) fn of(vm: &Vm, o: &Obj) -> Self {
        let (area_id, area_rev) = if o.kind == Kind::Turf {
            o.loc
                .and_then(|aid| vm.obj(aid).filter(|a| a.kind == Kind::Area).map(|a| (aid.0, a.vars.rev())))
                .unwrap_or((0, 0))
        } else {
            (0, 0)
        };
        Self { birth: o.birth, revision: o.vars.rev(), dir: o.dir_mode, area_id, area_rev }
    }

    #[inline]
    pub(super) fn of_non_turf(o: &Obj) -> Self {
        Self { birth: o.birth, revision: o.vars.rev(), dir: o.dir_mode, area_id: 0, area_rev: 0 }
    }

    pub(super) fn reusable(self) -> bool {
        self.revision != VarStore::LAST_REV && self.area_rev != VarStore::LAST_REV
    }

    #[inline]
    pub(super) fn current(self, vm: &Vm, o: &Obj) -> bool {
        self.reusable() && self == Self::of(vm, o)
    }

    #[inline]
    pub(super) fn current_non_turf(self, o: &Obj) -> bool {
        self.revision != VarStore::LAST_REV
            && self.birth == o.birth
            && self.revision == o.vars.rev()
            && self.dir == o.dir_mode
    }

    #[inline]
    pub(super) fn area_pair(self) -> Option<(ObjId, u32)> {
        (self.area_id != 0).then_some((ObjId(self.area_id), self.area_rev))
    }

    /// Fast turf stamp check assuming `(area_id, area_rev)` was already validated
    /// at the chunk level. Falls back to full `current(vm, o)` when `area_id == 0`.
    #[inline]
    pub(super) fn current_turf_with_checked_area(self, vm: &Vm, o: &Obj) -> bool {
        if self.area_id == 0 {
            return self.current(vm, o);
        }
        self.revision != VarStore::LAST_REV
            && self.area_rev != VarStore::LAST_REV
            && self.birth == o.birth
            && self.revision == o.vars.rev()
            && self.dir == o.dir_mode
            && o.loc == Some(ObjId(self.area_id))
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct TurfChildDep {
    pub id: ObjId,
    pub stamp: Stamp,
    pub contents: Rc<[ObjId]>,
}

impl TurfChildDep {
    #[inline]
    pub(super) fn current(&self, vm: &Vm) -> bool {
        vm.obj(self.id).is_some_and(|o| {
            self.stamp.current_non_turf(o)
                && o.contents.len() == self.contents.len()
                && (self.contents.is_empty()
                    || o.contents.iter().eq(self.contents.iter().copied()))
        })
    }
}

const PARTICLE_FIELDS: &[&str] = &[
    "width", "height", "count", "spawning", "bound1", "bound2", "gravity", "gradient",
    "transform", "lifespan", "fade", "fadein", "icon", "icon_state", "color",
    "color_change", "position", "velocity", "scale", "grow", "rotation", "spin",
    "friction", "drift",
];

#[derive(Default)]
pub(super) struct Dependencies {
    children: Vec<(ObjId, Stamp)>,
    turf_children: Vec<TurfChildDep>,
    interned: Vec<(ObjId, Stamp)>,
    interned_epoch: std::cell::Cell<u64>,
    icon_resources: Vec<(ObjId, ResourceFile)>,
    lists_valid: Option<Rc<std::cell::Cell<bool>>>,
    items: usize,
    animation: Option<Box<[Input]>>,
    child_animations: Vec<(ObjId, Box<[Input]>)>,
}

impl Dependencies {
    fn list(&mut self, list: &ListRef, lists: &mut Vec<ListRef>) -> Option<()> {
        let l = list.borrow();
        self.items += 1 + l.items.len();
        if self.items > MAX_INPUTS || !l.items.iter().all(|v| scalar(v) || matches!(v, Value::Ref(_))) {
            return None;
        }
        lists.push(list.clone());
        Some(())
    }

    fn icon(&mut self, vm: &Vm, value: &Value) -> Option<()> {
        let (Value::Ref(id) | Value::Icon(id)) = value else { return None };
        if self.icon_resources.len() >= MAX_INPUTS { return None; }
        let resource = vm.ext.icons.get(id)?.ready_resource()?;
        self.icon_resources.push((*id, resource.clone()));
        Some(())
    }

    fn child(&mut self, vm: &Vm, id: ObjId) -> Option<()> {
        if self.children.len() + self.interned.len() + self.turf_children.len() >= MAX_INPUTS {
            return None;
        }
        let obj = vm.obj(id)?;
        if obj.kind == Kind::Turf {
            return None;
        }
        let stamp = Stamp::of(vm, obj);
        if !stamp.reusable() { return None; }
        if obj.kind == Kind::Appearance {
            self.interned.push((id, stamp));
            self.interned_epoch.set(vm.interned_appearance_changes);
        } else {
            self.children.push((id, stamp));
        }
        Some(())
    }

    fn watch_list(&mut self, list: &ListRef, lists: &mut Vec<ListRef>) -> Option<()> {
        let len = list.borrow().items.len();
        self.items += 1 + len;
        if self.items > MAX_INPUTS {
            return None;
        }
        lists.push(list.clone());
        Some(())
    }

    fn particle_gen(
        &mut self,
        vm: &Vm,
        g: &crate::generator::Gen,
        depth: u32,
        lists: &mut Vec<ListRef>,
    ) -> Option<()> {
        if depth > 8 {
            return None;
        }
        match g {
            crate::generator::Gen::Base { a, b, .. } => {
                self.particle_val(vm, a, depth + 1, lists)?;
                self.particle_val(vm, b, depth + 1, lists)
            }
            crate::generator::Gen::Turn(inner, _) => self.particle_gen(vm, inner, depth + 1, lists),
            crate::generator::Gen::Op(inner, _, v) => {
                self.particle_gen(vm, inner, depth + 1, lists)?;
                self.particle_val(vm, v, depth + 1, lists)
            }
        }
    }

    fn particle_val(&mut self, vm: &Vm, val: &Value, depth: u32, lists: &mut Vec<ListRef>) -> Option<()> {
        if depth > 8 {
            return None;
        }
        match val {
            v if scalar(v) => Some(()),
            Value::List(l) => {
                self.watch_list(l, lists)?;
                let lb = l.borrow();
                for item in &lb.items {
                    self.particle_val(vm, item, depth + 1, lists)?;
                }
                for v in lb.assoc.values() {
                    self.particle_val(vm, v, depth + 1, lists)?;
                }
                Some(())
            }
            v @ (Value::Ref(ic) | Value::Icon(ic)) if vm.ext.icons.contains_key(ic) => self.icon(vm, v),
            v if vm.is_vector(v) || vm.is_matrix(v) => self.child(vm, v.as_ref()?),
            Value::Ref(gid) if vm.ext.generators.contains_key(gid) => {
                self.child(vm, *gid)?;
                let g = vm.ext.generators.get(gid)?;
                self.particle_gen(vm, g, depth + 1, lists)
            }
            _ => None,
        }
    }

    /// Track a `/particles` datum referenced via `atom.particles` so atoms with
    /// particle effects (including `/generator`, vectors, matrices, icons, and
    /// gradient/weighted lists) stay flat-cacheable without falling back to
    /// `Proof::Graph` (or failing `witness` capture beneath multi-Z openspace).
    fn particles(&mut self, vm: &Vm, pid: ObjId, lists: &mut Vec<ListRef>) -> Option<()> {
        self.child(vm, pid)?;
        if !vm.is_subtype_path(pid, "/particles") {
            return Some(());
        }
        let p = vm.obj(pid)?;
        for &key in PARTICLE_FIELDS {
            if let Some(v) = p.vars.get(&vm.syms, key) {
                self.particle_val(vm, v, 0, lists)?;
            }
        }
        Some(())
    }

    /// Track a `Kind::Turf` referenced through `vis_contents` (such as multi-z
    /// openspace viewing the turf below). Watches the child turf's own `Stamp`
    /// (areas are never rendered at `depth > 0`), its exact `contents` ID list,
    /// every movable's stamp inside `contents`, and recursively any rendered
    /// movables and nested layers up to `MAX_DEPTH`.
    fn turf_child(&mut self, vm: &Vm, id: ObjId, depth: u32, lists: &mut Vec<ListRef>) -> Option<()> {
        if self.children.len() + self.interned.len() + self.turf_children.len() >= MAX_INPUTS {
            return None;
        }
        let obj = vm.obj(id)?;
        if obj.kind != Kind::Turf {
            return None;
        }
        let stamp = Stamp::of_non_turf(obj);
        if !stamp.reusable() {
            return None;
        }
        let contents: Rc<[ObjId]> = obj.contents.iter().collect::<Vec<_>>().into();
        if self.children.len() + self.interned.len() + self.turf_children.len() + 1 + contents.len() > MAX_INPUTS {
            return None;
        }
        self.turf_children.push(TurfChildDep {
            id,
            stamp,
            contents: Rc::clone(&contents),
        });
        let turf_invis = obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
        let turf_flags = obj.vars.get_sym(sym::VIS_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as i32;
        if !(turf_invis >= 101.0) && (turf_flags & VIS_HIDE) == 0 {
            self.atom_inner(vm, id, depth + 1, true, lists)?;
        }
        for &cid in contents.iter() {
            let co = vm.obj(cid)?;
            if !co.kind.is_movable() {
                continue;
            }
            // Watch every movable in `contents` (even currently hidden ones) so
            // toggling `invisibility` or `VIS_HIDE` invalidates the parent tile.
            self.child(vm, cid)?;
            let invis = co.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
            let flags = co.vars.get_sym(sym::VIS_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as i32;
            if !(invis > 0.0) && (flags & VIS_HIDE) == 0 {
                self.atom_inner(vm, cid, depth + 1, false, lists)?;
            }
        }
        Some(())
    }

    // The store revision covers assignment, including replacement of a list
    // by another allocation. A live alias can still edit the original list
    // without calling the owning object's setter, even at the same length.
    fn atom(&mut self, vm: &Vm, id: ObjId, depth: u32, lists: &mut Vec<ListRef>) -> Option<()> {
        self.atom_inner(vm, id, depth, false, lists)
    }

    fn atom_inner(&mut self, vm: &Vm, id: ObjId, depth: u32, allow_turf: bool, lists: &mut Vec<ListRef>) -> Option<()> {
        let o = vm.obj(id)?;
        if depth > 0 && o.kind == Kind::Turf && !allow_turf {
            return None;
        }
        if vm.ext.animations.contains_key(&id) {
            if depth == 0 {
                let mut tracks = Vec::new();
                animation(vm, &mut tracks, id)?;
                self.animation = Some(tracks.into_boxed_slice());
            } else if !self.child_animations.iter().any(|(cid, _)| *cid == id) {
                if self.child_animations.len() >= 16 {
                    return None;
                }
                let mut tracks = Vec::new();
                animation(vm, &mut tracks, id)?;
                self.child_animations.push((id, tracks.into_boxed_slice()));
            }
        }
        for &k in APPEARANCE_VAR_SYMS.iter().chain(&[sym::STEP_X, sym::STEP_Y, sym::PARTICLES]) {
            if !appearance_field(k) || matches!(k, sym::UNDERLAYS | sym::OVERLAYS | sym::FILTERS) {
                continue;
            }
            match o.vars.get_sym(k) {
                None => {}
                Some(v) if scalar(v) => {}
                Some(Value::List(l)) if matches!(k, sym::COLOR | sym::TRANSFORM) => {
                    if !l.borrow().items.iter().all(scalar) {
                        return None;
                    }
                    self.list(l, lists)?;
                }
                Some(v) if k == sym::TRANSFORM && vm.is_matrix(v) => self.child(vm, v.as_ref()?)?,
                Some(v @ (Value::Ref(ic) | Value::Icon(ic)))
                    if k == sym::ICON && vm.ext.icons.contains_key(ic) =>
                {
                    self.icon(vm, v)?;
                }
                Some(Value::Ref(pid)) if k == sym::PARTICLES => self.particles(vm, *pid, lists)?,
                _ => return None,
            }
        }
        if let Some(Value::List(l)) = o.vars.get_sym(sym::FILTERS) {
            self.list(l, lists)?;
            for fid in l.borrow().items.iter().filter_map(Value::as_ref) {
                if vm.ext.animations.contains_key(&fid)
                    && !self.child_animations.iter().any(|(cid, _)| *cid == fid)
                {
                    if self.child_animations.len() >= 16 {
                        return None;
                    }
                    let mut tracks = Vec::new();
                    animation(vm, &mut tracks, fid)?;
                    self.child_animations.push((fid, tracks.into_boxed_slice()));
                }
                self.child(vm, fid)?;
                let f = vm.obj(fid)?;
                for key in FILTER_FIELDS.iter().copied().chain(["icon", "transform"]) {
                    match f.vars.get(&vm.syms, key) {
                        None => {}
                        Some(v) if scalar(v) => {}
                        Some(Value::List(l)) if l.borrow().items.iter().all(scalar) => self.list(l, lists)?,
                        Some(v) if key == "icon" => self.icon(vm, v)?,
                        Some(v) if key == "transform" && vm.is_matrix(v) => self.child(vm, v.as_ref()?)?,
                        _ => return None,
                    }
                }
            }
        }
        if depth < MAX_DEPTH {
            for k in [sym::UNDERLAYS, sym::OVERLAYS, sym::VIS_CONTENTS] {
                let proxy = (k == sym::VIS_CONTENTS).then(|| vm.vis_contents_lists.get(&id)).flatten();
                let Some(l) = proxy.or_else(|| match o.vars.get_sym(k) {
                    Some(Value::List(l)) => Some(l),
                    _ => None,
                }) else {
                    continue;
                };
                self.list(l, lists)?;
                for child in l.borrow().items.iter().filter_map(Value::as_ref) {
                    if k == sym::VIS_CONTENTS {
                        if child == id {
                            continue;
                        }
                        let co = vm.obj(child)?;
                        if co.kind == Kind::Area {
                            self.child(vm, child)?;
                            continue;
                        }
                        if co.kind == Kind::Turf {
                            self.turf_child(vm, child, depth, lists)?;
                        } else {
                            self.child(vm, child)?;
                            let invis = co.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
                            let flags = co.vars.get_sym(sym::VIS_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as i32;
                            if !(invis >= 101.0) && (flags & VIS_HIDE) == 0 {
                                self.atom(vm, child, depth + 1, lists)?;
                            }
                        }
                    } else {
                        self.child(vm, child)?;
                        self.atom(vm, child, depth + 1, lists)?;
                    }
                }
            }
            if depth == 0 && o.kind == Kind::Turf {
                if let Some(aid) = o.loc.filter(|&aid| vm.obj(aid).is_some_and(|a| a.kind == Kind::Area)) {
                    if vm.area_has_visuals(aid) {
                        self.child(vm, aid)?;
                        self.atom(vm, aid, depth + 1, lists)?;
                    } else if let Some(area) = vm.obj(aid) {
                        // Stamp already records (area_id, area_rev), which catches
                        // area replacement, direct var writes, and lazy list creation.
                        // Only watch already-materialized lists for alias mutations.
                        for k in [sym::UNDERLAYS, sym::OVERLAYS, sym::VIS_CONTENTS] {
                            let proxy = (k == sym::VIS_CONTENTS).then(|| vm.vis_contents_lists.get(&aid)).flatten();
                            if let Some(l) = proxy.or_else(|| match area.vars.get_sym(k) {
                                Some(Value::List(l)) => Some(l),
                                _ => None,
                            }) {
                                self.list(l, lists)?;
                            }
                        }
                    }
                }
            }
        }
        Some(())
    }

    #[inline]
    fn matches(&self, vm: &Vm, id: ObjId, scratch: &mut Vec<Input>) -> bool {
        self.matches_inner(vm, id, scratch, true)
    }

    /// Strict read-only dependency check that never writes `interned_epoch` (`Cell<u64>`),
    /// safe to execute concurrently across worker threads while `&Vm` is immutable.
    #[inline]
    fn matches_readonly(&self, vm: &Vm, id: ObjId, scratch: &mut Vec<Input>) -> bool {
        self.matches_inner(vm, id, scratch, false)
    }

    #[inline]
    fn matches_inner(&self, vm: &Vm, id: ObjId, scratch: &mut Vec<Input>, update_epoch: bool) -> bool {
        let current = |(id, stamp): &(ObjId, Stamp)| vm.obj(*id).is_some_and(|o| stamp.current_non_turf(o));
        // Interned appearance fields change only on an internal edit or
        // explicit deletion. Aliased lists inside them are watched separately.
        if !self.interned.is_empty()
            && (self.interned_epoch.get() != vm.interned_appearance_changes || vm.interned_appearance_changes == u64::MAX)
        {
            if !self.interned.iter().all(current) { return false; }
            if update_epoch {
                self.interned_epoch.set(vm.interned_appearance_changes);
            }
        }
        self.lists_valid.as_ref().is_none_or(|v| v.get())
            && self.children.iter().all(current)
            && self.turf_children.iter().all(|tc| tc.current(vm))
            && (self.icon_resources.is_empty()
                || self.icon_resources.iter().all(|(id, file)| vm.ext.icons.get(id).and_then(|i| i.ready_resource()) == Some(file)))
            && self.animation.as_ref().is_none_or(|saved| {
                scratch.clear();
                animation(vm, scratch, id).is_some() && saved.as_ref() == scratch
            })
            && (self.child_animations.is_empty()
                || self.child_animations.iter().all(|(cid, saved)| {
                    scratch.clear();
                    animation(vm, scratch, *cid).is_some() && saved.as_ref() == scratch
                }))
    }

    fn bytes(&self) -> usize {
        self.icon_resources.capacity() * std::mem::size_of::<(ObjId, ResourceFile)>()
            + (self.children.capacity() + self.interned.capacity()) * std::mem::size_of::<(ObjId, Stamp)>()
            + self.turf_children.capacity() * std::mem::size_of::<TurfChildDep>()
            + self.turf_children.iter().map(|tc| tc.contents.len() * std::mem::size_of::<ObjId>()).sum::<usize>()
            + self
                .animation
                .as_ref()
                .map_or(0, |a| std::mem::size_of_val(&**a) + a.iter().map(Input::heap_bytes).sum::<usize>())
            + self.child_animations.capacity() * std::mem::size_of::<(ObjId, Box<[Input]>)>()
            + self
                .child_animations
                .iter()
                .map(|(_, a)| std::mem::size_of_val(&**a) + a.iter().map(Input::heap_bytes).sum::<usize>())
                .sum::<usize>()
            // Account for the weak subscriptions held by the lists.
            + self.items * std::mem::size_of::<std::rc::Weak<std::cell::Cell<bool>>>()
    }
}

/// Serialized appearances native views reuse between passes while their inputs stand.
#[derive(Default)]
pub(crate) struct AppearanceCache {
    entries: crate::fast::HashMap<ObjId, CachedAppearance>,
    scratch: Vec<Input>,
    settled: usize,
}

struct CachedAppearance {
    proof: Proof,
    json: Option<Rc<str>>,
    used: u64,
}

impl AppearanceCache {
    const SLACK: usize = 8192;
    const IDLE_TICKS: u64 = 200;
    const MAX_ENTRIES: usize = 65_536;

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.scratch.clear();
        self.scratch.shrink_to_fit();
        self.settled = 0;
    }

    pub(in crate::world) fn get(&mut self, vm: &Vm, id: ObjId) -> Option<Option<Rc<str>>> {
        if !vm.ext.animations.is_empty() && vm.ext.animations.contains_key(&id) {
            return None;
        }
        let hit = self.entries.get_mut(&id)?;
        let stamp = Stamp::of(vm, vm.obj(id)?);
        if hit.proof.matches_revision_with_stamp(vm, id, stamp, &mut self.scratch) != Some(true) {
            return None;
        }
        hit.used = vm.tick_count;
        Some(hit.json.clone())
    }

    /// False when the look cannot outlive this pass.
    pub(in crate::world) fn store(&mut self, vm: &mut Vm, id: ObjId, json: &Option<Rc<str>>) -> bool {
        self.sweep_with_cap(vm, Self::MAX_ENTRIES, Self::SLACK);
        let Some(proof) = Proof::capture(vm, id, &mut self.scratch).filter(Proof::is_timeless) else {
            self.entries.remove(&id);
            return false;
        };
        self.entries.insert(id, CachedAppearance { proof, json: json.clone(), used: vm.tick_count });
        true
    }

    fn sweep_with_cap(&mut self, vm: &Vm, max_entries: usize, slack: usize) {
        let over_cap = self.entries.len() >= max_entries;
        if !over_cap && self.entries.len() <= self.settled.saturating_mul(2).saturating_add(slack) {
            return;
        }
        if max_entries == 0 {
            self.clear();
            return;
        }
        let now = vm.tick_count;
        self.entries.retain(|id, entry| {
            vm.obj(*id).is_some() && now.saturating_sub(entry.used) < Self::IDLE_TICKS
        });
        if self.entries.len() >= max_entries {
            let target = max_entries / 2;
            let drop_count = self.entries.len().saturating_sub(target);
            if drop_count > 0 {
                let mut by_age: Vec<(u64, ObjId)> = self.entries.iter().map(|(&id, e)| (e.used, id)).collect();
                by_age.select_nth_unstable(drop_count - 1);
                for &(_, id) in &by_age[..drop_count] {
                    self.entries.remove(&id);
                }
            }
        }
        if self.entries.capacity() > self.entries.len().saturating_mul(4).max(slack) {
            self.entries.shrink_to_fit();
        }
        self.settled = self.entries.len();
    }

    #[cfg(test)]
    pub(in crate::world) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(in crate::world) fn contains(&self, id: ObjId) -> bool {
        self.entries.contains_key(&id)
    }

    #[cfg(test)]
    pub(in crate::world) fn sweep_for_test(&mut self, vm: &Vm, max_entries: usize, slack: usize) {
        self.sweep_with_cap(vm, max_entries, slack);
    }
}

pub(super) enum Proof {
    Revision(Stamp, Option<Box<Dependencies>>),
    Graph(Box<[Input]>),
}

impl Proof {
    pub(super) fn capture(vm: &mut Vm, id: ObjId, scratch: &mut Vec<Input>) -> Option<Self> {
        let mut deps = Dependencies::default();
        let mut lists = Vec::new();
        if deps.atom(vm, id, 0, &mut lists).is_some() {
            if !lists.is_empty() {
                let valid = Rc::new(std::cell::Cell::new(true));
                lists.sort_unstable_by_key(Rc::as_ptr);
                lists.dedup_by(|a, b| Rc::ptr_eq(a, b));
                deps.items = lists.len();
                for list in lists { list.try_borrow_mut().ok()?.watch_items(&valid); }
                deps.lists_valid = Some(valid);
            }
            let deps = (deps.animation.is_some()
                || !deps.child_animations.is_empty()
                || !deps.children.is_empty()
                || !deps.turf_children.is_empty()
                || !deps.interned.is_empty()
                || !deps.icon_resources.is_empty()
                || deps.lists_valid.is_some())
                .then(|| {
                    deps.children.shrink_to_fit();
                    deps.turf_children.shrink_to_fit();
                    deps.interned.shrink_to_fit();
                    deps.icon_resources.shrink_to_fit();
                    deps.child_animations.shrink_to_fit();
                    Box::new(deps)
                });
            return Some(Self::Revision(Stamp::of(vm, vm.obj(id)?), deps));
        }
        scratch.clear();
        graph(vm, scratch, id, 0)?;
        Some(Self::Graph(scratch.clone().into_boxed_slice()))
    }

    pub(super) fn matches(&self, vm: &mut Vm, id: ObjId, scratch: &mut Vec<Input>) -> bool {
        match self {
            Self::Revision(stamp, deps) => {
                vm.obj(id).is_some_and(|o| stamp.current(vm, o)) && deps.as_ref().is_none_or(|d| d.matches(vm, id, scratch))
            }
            Self::Graph(inputs) => {
                scratch.clear();
                graph(vm, scratch, id, 0).is_some() && inputs.as_ref() == scratch.as_slice()
            }
        }
    }

    /// Read-only revision check reusing an already-computed `Stamp` (hot world_row path).
    #[inline]
    pub(super) fn matches_revision_with_stamp(&self, vm: &Vm, id: ObjId, stamp: Stamp, scratch: &mut Vec<Input>) -> Option<bool> {
        let Self::Revision(saved, deps) = self else { return None };
        if !stamp.reusable() || *saved != stamp {
            return Some(false);
        }
        Some(deps.as_ref().is_none_or(|d| d.matches(vm, id, scratch)))
    }

    /// Read-only dependency check when the caller already verified that the
    /// atom's own `Stamp` is reusable and unchanged since the row was built.
    #[inline]
    pub(super) fn matches_revision_deps_only(&self, vm: &Vm, id: ObjId, scratch: &mut Vec<Input>) -> bool {
        match self {
            Self::Revision(_, None) => true,
            Self::Revision(_, Some(deps)) => deps.matches(vm, id, scratch),
            Self::Graph(_) => false,
        }
    }

    /// Strict read-only variant of `matches_revision_deps_only` that never mutates
    /// `interned_epoch` (`Cell<u64>`), safe for parallel chunk pre-validation.
    #[inline]
    pub(super) fn matches_revision_deps_only_readonly(&self, vm: &Vm, id: ObjId, scratch: &mut Vec<Input>) -> bool {
        match self {
            Self::Revision(_, None) => true,
            Self::Revision(_, Some(deps)) => deps.matches_readonly(vm, id, scratch),
            Self::Graph(_) => false,
        }
    }

    /// Extract flat per-tile dependency checks (`lists_valid`, `children`,
    /// `interned`, `icon_resources`) so `Tile::drawn`, `ChunkEntry`, and HUD fast-paths can
    /// revalidate unchanged entries without chasing `Row -> Box<Witness> -> Rc<Proof> -> Box<Dependencies>`.
    /// Returns `false` if this proof requires the full `matches_revision_deps_only` path.
    pub(super) fn extract_flat_deps(
        &self,
        vm: &Vm,
        lists: &mut Vec<Rc<std::cell::Cell<bool>>>,
        children: &mut Vec<(ObjId, Stamp)>,
        turf_children: Option<&mut Vec<TurfChildDep>>,
        interned: &mut Vec<(ObjId, Stamp)>,
        icon_resources: &mut Vec<(ObjId, ResourceFile)>,
    ) -> bool {
        match self {
            Self::Revision(_, None) => true,
            Self::Revision(_, Some(d)) => {
                if d.animation.is_some() || !d.child_animations.is_empty() {
                    return false;
                }
                if !d.turf_children.is_empty() {
                    let Some(out) = turf_children else {
                        return false;
                    };
                    out.extend(d.turf_children.iter().cloned());
                }
                if !d.interned.is_empty() {
                    if vm.interned_appearance_changes == u64::MAX {
                        return false;
                    }
                    if d.interned_epoch.get() != vm.interned_appearance_changes {
                        if !d.interned.iter().all(|(id, stamp)| vm.obj(*id).is_some_and(|o| stamp.current_non_turf(o))) {
                            return false;
                        }
                        d.interned_epoch.set(vm.interned_appearance_changes);
                    }
                    interned.extend_from_slice(&d.interned);
                }
                if let Some(v) = &d.lists_valid {
                    lists.push(Rc::clone(v));
                }
                children.extend_from_slice(&d.children);
                if !d.icon_resources.is_empty() {
                    icon_resources.extend(d.icon_resources.iter().cloned());
                }
                true
            }
            Self::Graph(_) => false,
        }
    }

    /// Running animations also depend on the clock, and a graph has to be walked in full.
    fn is_timeless(&self) -> bool {
        matches!(self, Self::Revision(_, deps) if deps.as_ref()
            .is_none_or(|d| d.animation.is_none() && d.child_animations.is_empty()))
    }

    /// Return the root `Stamp` if this proof is a simple dependency-free
    /// `Proof::Revision(stamp, None)`.
    #[inline]
    pub(super) fn simple_stamp(&self) -> Option<Stamp> {
        match self {
            Self::Revision(stamp, None) => Some(*stamp),
            _ => None,
        }
    }

    /// Read-only revision check for retained screen HUD rows without `&mut Vm`.
    #[inline]
    pub(super) fn matches_revision(&self, vm: &Vm, id: ObjId, scratch: &mut Vec<Input>) -> bool {
        let Self::Revision(stamp, deps) = self else { return false };
        vm.obj(id).is_some_and(|o| stamp.current_non_turf(o)) && deps.as_ref().is_none_or(|d| d.matches(vm, id, scratch))
    }

    pub(super) fn heap_bytes(&self) -> usize {
        match self {
            Self::Revision(_, deps) => deps.as_ref().map_or(0, |d| std::mem::size_of::<Dependencies>() + d.bytes()),
            Self::Graph(inputs) => {
                std::mem::size_of_val(&**inputs) + inputs.iter().map(Input::heap_bytes).sum::<usize>()
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct JsonInput(serde_json::Value);

impl PartialEq for JsonInput {
    fn eq(&self, other: &Self) -> bool {
        fn same(a: &serde_json::Value, b: &serde_json::Value) -> bool {
            use serde_json::Value::*;
            match (a, b) {
                // JSON prints positive and negative floating zero differently.
                (Number(a), Number(b)) if a.is_f64() || b.is_f64() => {
                    a.is_f64() == b.is_f64() && a.as_f64().map(f64::to_bits) == b.as_f64().map(f64::to_bits)
                }
                (Array(a), Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
                (Object(a), Object(b)) => {
                    a.len() == b.len() && a.iter().zip(b).all(|((k, a), (l, b))| k == l && same(a, b))
                }
                _ => a == b,
            }
        }
        same(&self.0, &other.0)
    }
}

// Structure and order are part of the witness. Numeric keys retain all f32
// bits. Lists are sampled by value, never by their Rc or their length alone.
#[derive(Clone, PartialEq)]
pub(super) enum Input {
    Atom(usize, Kind, AppearanceDir),
    Missing,
    Scalar(Key),
    List(usize),
    Matrix([u32; 6]),
    Json(JsonInput),
    Track(u32, i32, usize),
    Step(u32, i32, usize),
    Property(&'static str),
}

impl Input {
    fn heap_bytes(&self) -> usize {
        fn json_size(v: &serde_json::Value) -> usize {
            use serde_json::Value::*;
            match v {
                String(s) => s.capacity(),
                Array(a) => {
                    a.capacity() * std::mem::size_of::<serde_json::Value>() + a.iter().map(json_size).sum::<usize>()
                }
                Object(o) => o.iter().map(|(k, v)| 128 + k.capacity() + json_size(v)).sum(),
                _ => 0,
            }
        }
        match self {
            Input::Scalar(Key::Text(t)) => t.as_str().len(),
            Input::Scalar(Key::Res(r)) => r.len(),
            Input::Json(j) => json_size(&j.0),
            _ => 0,
        }
    }
}

const MAX_INPUTS: usize = 4096;

fn value(out: &mut Vec<Input>, v: &Value) -> Option<()> {
    if out.len() >= MAX_INPUTS {
        return None;
    }
    match v {
        Value::List(l) => {
            let l = l.borrow();
            out.push(Input::List(l.items.len()));
            // Color and affine lists consume scalar elements only.
            for v in &l.items {
                if !scalar(v) {
                    return None;
                }
                value(out, v)?;
            }
        }
        Value::Ref(_)
        | Value::Icon(_)
        | Value::Path(_)
        | Value::Null
        | Value::Num(_)
        | Value::Text(_)
        | Value::Resource(_) => out.push(Input::Scalar(v.key())),
        _ => return None,
    }
    Some(())
}

fn filter(vm: &mut Vm, out: &mut Vec<Input>, id: ObjId) -> Option<()> {
    if vm.obj(id).is_none_or(|o| Some(o.ty) != vm.ty_dm_filter) {
        out.push(Input::Missing);
        return Some(());
    }
    let o = vm.obj(id)?;
    for &key in FILTER_FIELDS {
        value(out, o.vars.get(&vm.syms, key).unwrap_or(&Value::Null))?;
    }
    let tr = o.vars.get(&vm.syms, "transform").unwrap_or(&Value::Null);
    let icon = o.vars.get_sym(sym::ICON).cloned().unwrap_or(Value::Null);
    if vm.is_matrix(tr) {
        out.push(Input::Matrix(vm.mat_of(tr.as_ref()?).map(f32::to_bits)));
    } else {
        value(out, tr)?;
    }
    value(out, &vm.icon_var_value(icon))?;
    animation(vm, out, id)
}

fn animation(vm: &Vm, out: &mut Vec<Input>, id: ObjId) -> Option<()> {
    let now = vm.caches.view_time.unwrap_or(vm.time);
    for t in vm
        .ext
        .animations
        .get(&id)
        .into_iter()
        .flatten()
        .filter(|t| t.loops <= 0 || t.start + t.duration() * t.loops as f32 > now)
    {
        out.push(Input::Track(t.start.to_bits(), t.loops, t.steps.len()));
        for s in &t.steps {
            out.push(Input::Step(s.time.to_bits(), s.easing, s.vars.len()));
            for (k, from, to) in &s.vars {
                if out.len() >= MAX_INPUTS {
                    return None;
                }
                out.extend([
                    Input::Property(k),
                    Input::Json(JsonInput(from.clone())),
                    Input::Json(JsonInput(to.clone())),
                ]);
            }
        }
    }
    Some(())
}

fn graph(vm: &mut Vm, out: &mut Vec<Input>, id: ObjId, depth: u32) -> Option<()> {
    if out.len() >= MAX_INPUTS {
        return None;
    }
    let Some(o) = vm.obj(id) else {
        out.push(Input::Missing);
        return Some(());
    };
    if depth > 0 && o.kind == Kind::Turf {
        return None;
    }
    let area_child = (depth == 0 && o.kind == Kind::Turf)
        .then(|| o.loc.filter(|&aid| vm.area_has_visuals(aid)))
        .flatten();
    out.push(Input::Atom(o.ty.index(), o.kind, o.dir_mode));
    for &k in APPEARANCE_VAR_SYMS.iter().chain(&[sym::STEP_X, sym::STEP_Y]) {
        if !appearance_field(k) || matches!(k, sym::OVERLAYS | sym::UNDERLAYS | sym::FILTERS) {
            continue;
        }
        let v = o.vars.get_sym(k).unwrap_or(&Value::Null);
        if k == sym::TRANSFORM && vm.is_matrix(v) {
            out.push(Input::Matrix(vm.mat_of(v.as_ref()?).map(f32::to_bits)));
        } else {
            value(out, v)?;
        }
    }
    let icon = o.vars.get_sym(sym::ICON).and_then(Value::as_ref);
    let particles = o.vars.get_sym(sym::PARTICLES).and_then(Value::as_ref);
    let filters = o.vars.get_sym(sym::FILTERS).cloned();
    let layers = [
        o.vars.get_sym(sym::OVERLAYS).cloned(),
        o.vars.get_sym(sym::UNDERLAYS).cloned(),
        vm.vis_contents_lists.get(&id).cloned().map(Value::List).or_else(|| o.vars.get_sym(sym::VIS_CONTENTS).cloned()),
    ];
    if let Some(ic) = icon {
        if vm.ext.icons.contains_key(&ic) {
            value(out, &vm.icon_resource(ic))?;
        } else if let Some(o) = vm.obj(ic) {
            for k in [sym::ICON, sym::ICON_STATE] {
                value(out, o.vars.get_sym(k).unwrap_or(&Value::Null))?;
            }
        } else {
            out.push(Input::Missing);
        }
    }
    out.push(Input::Json(JsonInput(particles.and_then(|p| vm.particle_json(p)).unwrap_or_default())));
    animation(vm, out, id)?;
    let filter_count = out.len();
    out.push(Input::List(0));
    if let Some(Value::List(l)) = filters {
        let l = l.borrow();
        let mut count = 0;
        for fid in l.items.iter().filter_map(Value::as_ref) {
            count += 1;
            if out.len() >= MAX_INPUTS {
                return None;
            }
            out.push(Input::Scalar(Key::Ref(fid)));
            filter(vm, out, fid)?;
        }
        out[filter_count] = Input::List(count);
    }
    if depth < MAX_DEPTH {
        for (index, layer) in layers.into_iter().enumerate() {
            let Some(Value::List(l)) = layer else {
                out.push(Input::List(0));
                continue;
            };
            let list = l.borrow();
            // vis_contents limits references; overlays limit raw elements.
            let items = list.items.iter().filter(|v| index < 2 || v.as_ref().is_some()).take(MAX_LAYERS);
            let marker = out.len();
            out.push(Input::List(0));
            let mut n = 0;
            for v in items {
                n += 1;
                // A type used as an overlay evaluates DM initializers. They
                // can depend on mutable globals, so always serialize that row.
                if matches!(v, Value::Path(_)) {
                    return None;
                }
                value(out, v)?;
                if let Some(child) = v.as_ref() {
                    graph(vm, out, child, depth + 1)?;
                }
            }
            out[marker] = Input::List(n);
        }
        if let Some(aid) = area_child {
            out.push(Input::Scalar(Key::Ref(aid)));
            graph(vm, out, aid, depth + 1)?;
        }
    }
    Some(())
}
