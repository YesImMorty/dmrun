use super::*;

type Coord = (i32, i32, i32);

pub(super) struct Candidate {
    pub id: ObjId,
    pub x: i32,
    pub y: i32,
    pub rank: u8,
    pub kind: Kind,
    pub multi: bool,
    pub stamp: proof::Stamp,
    pub invisibility: f32,
    pub glide: f32,
    pub row_pass: u64,
    pub row: Option<(Option<std::num::NonZeroU64>, Option<Handle>)>,
}

impl Candidate {
    #[allow(clippy::too_many_arguments)]
    pub fn row_handle<'a>(
        &'a mut self,
        vm: &mut Vm,
        builder: &mut rows::Builder,
        client: ObjId,
        catalog: Option<std::num::NonZeroU64>,
        z: i32,
        tile_pass: u64,
        icon_size: (u16, u16),
        budget: &Rc<Budget>,
    ) -> Option<&'a Handle> {
        self.row_handle_with_hint(vm, builder, client, catalog, z, tile_pass, icon_size, None, budget)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn row_handle_with_hint<'a>(
        &'a mut self,
        vm: &mut Vm,
        builder: &mut rows::Builder,
        client: ObjId,
        catalog: Option<std::num::NonZeroU64>,
        z: i32,
        tile_pass: u64,
        icon_size: (u16, u16),
        external_hint: Option<&Handle>,
        budget: &Rc<Budget>,
    ) -> Option<&'a Handle> {
        if self.row_pass != tile_pass || self.row.as_ref().is_none_or(|(lang, _)| *lang != catalog) {
            let placement = Placement::World {
                x: self.x,
                y: self.y,
                z,
                rank: self.rank,
                glide: (self.rank > 0 && self.glide != 0.0).then(|| self.glide.to_bits()),
            };
            let built = {
                let hint = self
                    .row
                    .as_ref()
                    .and_then(|(lang, r)| (*lang == catalog).then_some(r.as_ref()).flatten())
                    .or(external_hint);
                builder.world_row(vm, self.id, placement, client, catalog, self.stamp, icon_size, hint, budget)
            };
            self.row = Some((catalog, built));
            self.row_pass = tile_pass;
        }
        self.row.as_ref()?.1.as_ref()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn visible_row<'a>(
        &'a mut self,
        vm: &mut Vm,
        builder: &mut rows::Builder,
        client: ObjId,
        catalog: Option<std::num::NonZeroU64>,
        z: i32,
        tile_pass: u64,
        icon_size: (u16, u16),
        budget: &Rc<Budget>,
    ) -> Option<&'a Handle> {
        self.row_handle(vm, builder, client, catalog, z, tile_pass, icon_size, budget)
            .filter(|r| !r.json.is_empty())
    }
}

struct TileDrawnSlot {
    pass: u64,
    atoms_rev: u64,
    key: Option<(Option<std::num::NonZeroU64>, u32)>,
    icon_size: (u16, u16),
    z: i32,
    has_omitted: bool,
    flat_valid: bool,
    see_min: f32,
    see_max_excl: f32,
    flat_interned_epoch: std::cell::Cell<u64>,
    flat_lists: Vec<Rc<std::cell::Cell<bool>>>,
    flat_children: Vec<(ObjId, proof::Stamp)>,
    flat_turf_children: Vec<proof::TurfChildDep>,
    flat_interned: Vec<(ObjId, proof::Stamp)>,
    flat_icon_resources: Vec<(ObjId, ResourceFile)>,
    drawn: Vec<Handle>,
    rev: u64,
}

impl TileDrawnSlot {
    fn new() -> Self {
        Self {
            pass: u64::MAX,
            atoms_rev: 0,
            key: None,
            icon_size: (0, 0),
            z: 0,
            has_omitted: false,
            flat_valid: false,
            see_min: f32::NEG_INFINITY,
            see_max_excl: f32::INFINITY,
            flat_interned_epoch: std::cell::Cell::new(0),
            flat_lists: Vec::new(),
            flat_children: Vec::new(),
            flat_turf_children: Vec::new(),
            flat_interned: Vec::new(),
            flat_icon_resources: Vec::new(),
            drawn: Vec::new(),
            rev: 1,
        }
    }
}

pub(super) struct Tile {
    turf: ObjId,
    pass: u64,
    full_pass: u64,
    atoms_rev: u64,
    pub atoms: Vec<Candidate>,
    pub multi: bool,
    /// 2-slot LRU cache keyed by `(catalog, see_bits)` so ghosts (`see=60/100`)
    /// and living mobs (`see=25`) do not thrash each other on overlapping turfs.
    slots: [TileDrawnSlot; 2],
    last_slot: u8,
}

impl Tile {
    #[inline]
    pub fn pass(&self) -> u64 {
        self.pass
    }

    #[inline]
    pub fn drawn_has_omitted(&self) -> bool {
        self.slots[usize::from(self.last_slot)].has_omitted
    }

    /// Exact `[see_min, see_max_excl)` interval of `see_invisible` values for which
    /// this tile's most recently drawn slot yields the exact same visible atom set.
    #[inline]
    pub fn see_bounds(&self) -> (f32, f32) {
        let slot = &self.slots[usize::from(self.last_slot)];
        (slot.see_min, slot.see_max_excl)
    }

    /// Expose flat dependency vectors when this tile's most recently drawn slot
    /// is cleanly flat-validatable without animations or `Proof::Graph`.
    #[allow(clippy::type_complexity)]
    #[inline]
    pub fn flat_deps(
        &self,
    ) -> Option<(
        &[Rc<std::cell::Cell<bool>>],
        &[(ObjId, proof::Stamp)],
        &[proof::TurfChildDep],
        &[(ObjId, proof::Stamp)],
        &[(ObjId, ResourceFile)],
    )> {
        let slot = &self.slots[usize::from(self.last_slot)];
        (slot.flat_valid && !slot.has_omitted).then_some((
            slot.flat_lists.as_slice(),
            slot.flat_children.as_slice(),
            slot.flat_turf_children.as_slice(),
            slot.flat_interned.as_slice(),
            slot.flat_icon_resources.as_slice(),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn drawn(
        &mut self,
        vm: &mut Vm,
        builder: &mut rows::Builder,
        client: ObjId,
        catalog: Option<std::num::NonZeroU64>,
        z: i32,
        see: f32,
        icon_size: (u16, u16),
        budget: &Rc<Budget>,
    ) -> &[Handle] {
        self.drawn_with_hints(vm, builder, client, catalog, z, see, icon_size, None, budget)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn drawn_with_hints(
        &mut self,
        vm: &mut Vm,
        builder: &mut rows::Builder,
        client: ObjId,
        catalog: Option<std::num::NonZeroU64>,
        z: i32,
        see: f32,
        icon_size: (u16, u16),
        old_tile_rows: Option<&[Handle]>,
        budget: &Rc<Budget>,
    ) -> &[Handle] {
        let key = (catalog, see.to_bits());
        let slot_idx = if self.slots[0].key == Some(key) {
            0
        } else if self.slots[1].key == Some(key) {
            1
        } else if self.slots[0].key.is_none() {
            0
        } else if self.slots[1].key.is_none() {
            1
        } else {
            1 - usize::from(self.last_slot)
        };
        self.last_slot = slot_idx as u8;
        let tile_pass = self.pass;
        let atoms_rev = self.atoms_rev;
        let slot = &mut self.slots[slot_idx];
        if slot.pass == tile_pass && slot.key == Some(key) {
            return &slot.drawn;
        }
        if slot.atoms_rev == atoms_rev
            && slot.key == Some(key)
            && slot.icon_size == icon_size
            && slot.z == z
            && !slot.has_omitted
        {
            if slot.flat_valid {
                let interned_ok = if slot.flat_interned.is_empty() {
                    true
                } else if slot.flat_interned_epoch.get() == vm.interned_appearance_changes
                    && vm.interned_appearance_changes != u64::MAX
                {
                    true
                } else if vm.interned_appearance_changes != u64::MAX
                    && slot
                        .flat_interned
                        .iter()
                        .all(|&(id, stamp)| vm.obj(id).is_some_and(|o| stamp.current_non_turf(o)))
                {
                    slot.flat_interned_epoch.set(vm.interned_appearance_changes);
                    true
                } else {
                    false
                };
                if interned_ok
                    && slot.flat_lists.iter().all(|v| v.get())
                    && slot.flat_children.iter().all(|&(id, stamp)| {
                        vm.obj(id).is_some_and(|o| stamp.current_non_turf(o))
                    })
                    && slot.flat_turf_children.iter().all(|tc| tc.current(vm))
                    && (slot.flat_icon_resources.is_empty()
                        || slot.flat_icon_resources.iter().all(|(id, file)| {
                            vm.ext.icons.get(id).and_then(|i| i.ready_resource()) == Some(file)
                        }))
                {
                    slot.pass = tile_pass;
                    return &slot.drawn;
                }
            } else if slot.drawn.iter().all(|row| row.world_deps_valid(vm, icon_size, &mut builder.inputs)) {
                slot.pass = tile_pass;
                return &slot.drawn;
            }
        }
        let mut idx = 0usize;
        let mut changed = false;
        let mut had_any_omitted = false;
        let mut has_unwitnessed_omitted = false;
        slot.flat_lists.clear();
        slot.flat_children.clear();
        slot.flat_turf_children.clear();
        slot.flat_interned.clear();
        slot.flat_icon_resources.clear();
        let mut flat_ok = true;
        let mut see_min = f32::NEG_INFINITY;
        let mut see_max_excl = f32::INFINITY;
        let mut hint_cursor = 0usize;
        for a in &mut self.atoms {
            if a.invisibility >= 101.0 {
                continue;
            }
            if a.invisibility <= 0.0 || a.invisibility <= see {
                if a.invisibility > 0.0 && a.invisibility > see_min {
                    see_min = a.invisibility;
                }
                let external_hint = if a.row.is_none() {
                    old_tile_rows.and_then(|rows| {
                        if let Some(h) = rows.get(hint_cursor).filter(|h| h.id == a.id) {
                            hint_cursor += 1;
                            return Some(h);
                        }
                        if let Some(pos) = rows.iter().position(|h| h.id == a.id) {
                            hint_cursor = pos + 1;
                            Some(&rows[pos])
                        } else {
                            None
                        }
                    })
                } else {
                    None
                };
                if let Some(row) = a.row_handle_with_hint(
                    vm,
                    builder,
                    client,
                    catalog,
                    z,
                    tile_pass,
                    icon_size,
                    external_hint,
                    budget,
                ) {
                    if !row.json.is_empty() {
                        if let Some(dst) = slot.drawn.get_mut(idx) {
                            if !Rc::ptr_eq(dst, row) {
                                *dst = row.clone();
                                changed = true;
                            }
                        } else {
                            slot.drawn.push(row.clone());
                            changed = true;
                        }
                        idx += 1;
                        if flat_ok
                            && !row.extract_flat_deps(
                                vm,
                                icon_size,
                                &mut slot.flat_lists,
                                &mut slot.flat_children,
                                &mut slot.flat_turf_children,
                                &mut slot.flat_interned,
                                &mut slot.flat_icon_resources,
                            )
                        {
                            flat_ok = false;
                        }
                    } else {
                        had_any_omitted = true;
                        // Witnessed empty-json (omitted) atoms (e.g. blank landmarks, markers,
                        // underfloor pipes, blank lighting) stay flat-validatable as long as
                        // their flat deps extract cleanly; only non-flat omitted atoms disable
                        // fast tile/chunk reuse.
                        if !flat_ok
                            || !row.extract_flat_deps(
                                vm,
                                icon_size,
                                &mut slot.flat_lists,
                                &mut slot.flat_children,
                                &mut slot.flat_turf_children,
                                &mut slot.flat_interned,
                                &mut slot.flat_icon_resources,
                            )
                        {
                            flat_ok = false;
                            has_unwitnessed_omitted = true;
                        }
                    }
                } else {
                    had_any_omitted = true;
                    flat_ok = false;
                    has_unwitnessed_omitted = true;
                }
            } else if a.invisibility < see_max_excl {
                see_max_excl = a.invisibility;
            }
        }
        if slot.drawn.len() != idx {
            slot.drawn.truncate(idx);
            changed = true;
        }
        slot.pass = tile_pass;
        slot.atoms_rev = atoms_rev;
        slot.key = Some(key);
        slot.icon_size = icon_size;
        slot.z = z;
        slot.see_min = see_min;
        slot.see_max_excl = see_max_excl;
        slot.has_omitted = has_unwitnessed_omitted || (!flat_ok && had_any_omitted);
        if !flat_ok {
            slot.flat_lists.clear();
            slot.flat_children.clear();
            slot.flat_turf_children.clear();
            slot.flat_interned.clear();
            slot.flat_icon_resources.clear();
        }
        slot.flat_valid = flat_ok;
        slot.flat_interned_epoch
            .set(if flat_ok && !slot.flat_interned.is_empty() { vm.interned_appearance_changes } else { 0 });
        if changed {
            slot.rev = slot.rev.wrapping_add(1).max(1);
        }
        &slot.drawn
    }
}

// Neighboring viewports overlap even when their camera columns differ.
// Cache only fully covered runs, so offscreen atoms are never serialized.
pub(super) const WIDTH: i32 = 4;

#[derive(Default)]
pub(super) struct Strip {
    built: bool,
    pass: u64,
    full_pass: u64,
    locale: Option<std::num::NonZeroU64>,
    see: u32,
    icon_size: (u16, u16),
    turfs: [u32; WIDTH as usize],
    revs: [u64; WIDTH as usize],
    fallback: bool,
    ends: [u16; WIDTH as usize],
    rows: Vec<Handle>,
}

// One grid lookup per tile. The index can contain holes left by deleted or
// offscreen turfs; checking the dense entry's ID makes those misses harmless.
#[derive(Default)]
pub(super) struct Tiles {
    indices: Vec<u32>,
    tiles: Vec<Tile>,
    strips: HashMap<Coord, Strip>,
    pass: u64,
    full_pass: u64,
}

impl Tiles {
    /// Advance the in-pass epoch after an early single-client observer subpass
    /// without evicting other clients' cached tiles or strips.
    pub fn finish_subpass(&mut self) {
        self.pass = self.pass.checked_add(1).expect("view pass overflow");
    }

    pub fn clear(&mut self) {
        let finished_full = self.full_pass;
        self.strips.retain(|_, s| s.full_pass == finished_full);
        let mut next = 0;
        self.tiles.retain(|tile| {
            if tile.full_pass != finished_full {
                return false;
            }
            self.indices[tile.turf.0 as usize] = next;
            next += 1;
            true
        });
        self.pass = self.pass.checked_add(1).expect("view pass overflow");
        self.full_pass = self.full_pass.checked_add(1).expect("view full_pass overflow");
    }

    #[allow(clippy::too_many_arguments)]
    pub fn strip(
        &mut self,
        vm: &mut Vm,
        builder: &mut rows::Builder,
        client: ObjId,
        locale: Option<std::num::NonZeroU64>,
        see: f32,
        pos: Coord,
        covered: std::ops::Range<usize>,
        icon_size: (u16, u16),
        budget: &Rc<Budget>,
    ) -> Option<&[Handle]> {
        let pass = self.pass;
        let full_pass = self.full_pass;
        let see_bits = see.to_bits();
        let needs_build = self.strips.get(&pos).is_none_or(|s| {
            !s.built || s.pass != pass || s.locale != locale || s.see != see_bits || s.icon_size != icon_size
        });
        if needs_build {
            // A neighbor may already have rendered this entire strip. Only
            // build it ourselves if every tile is actually in this viewport.
            if covered != (0..WIDTH as usize) {
                return None;
            }
            // Limit auxiliary storage for exceptionally large or sparse views.
            if self.strips.len() >= 4096 && !self.strips.contains_key(&pos) {
                return None;
            }
            let (x, y, z) = pos;
            let mut turfs = [0u32; WIDTH as usize];
            {
                let row_slice = vm.grid.row_slice(y, z);
                for (offset, slot) in turfs.iter_mut().enumerate() {
                    if let Some(turf) = vm.grid.get_in_row(row_slice, x + offset as i32, y, z) {
                        *slot = turf.0;
                    }
                }
            }
            let mut tile_indices = [None; WIDTH as usize];
            let mut revs = [0u64; WIDTH as usize];
            let mut fallback = false;
            let mut total_rows = 0usize;
            for (offset, &turf_raw) in turfs.iter().enumerate() {
                if turf_raw != 0 {
                    let tx = x + offset as i32;
                    if let Some(ti) = Self::at_turf_idx(&mut self.indices, &mut self.tiles, pass, full_pass, vm, ObjId(turf_raw), (tx, y, z)) {
                        let tile = &mut self.tiles[ti];
                        if tile.multi {
                            fallback = true;
                            break;
                        }
                        let rows = tile.drawn(vm, builder, client, locale, z, see, icon_size, budget);
                        total_rows += rows.len();
                        if total_rows > 256 {
                            fallback = true;
                            break;
                        }
                        tile_indices[offset] = Some(ti);
                        revs[offset] = tile.slots[usize::from(tile.last_slot)].rev;
                    }
                }
            }
            let strip = self.strips.entry(pos).or_default();
            let reuse = !fallback
                && !strip.fallback
                && strip.built
                && strip.locale == locale
                && strip.see == see_bits
                && strip.icon_size == icon_size
                && strip.turfs == turfs
                && strip.revs == revs;
            strip.built = true;
            strip.pass = pass;
            strip.full_pass = full_pass;
            if !reuse {
                strip.locale = locale;
                strip.see = see_bits;
                strip.icon_size = icon_size;
                strip.turfs = turfs;
                strip.revs = revs;
                strip.fallback = fallback;
                strip.rows.clear();
                if !fallback {
                    for (offset, ti) in tile_indices.into_iter().enumerate() {
                        if let Some(i) = ti {
                            let tile = &self.tiles[i];
                            strip.rows.extend_from_slice(&tile.slots[usize::from(tile.last_slot)].drawn);
                        }
                        strip.ends[offset] = strip.rows.len() as u16;
                    }
                }
            }
        }
        let strip = self.strips.get(&pos).filter(|s| !s.fallback)?;
        let from = covered.start.checked_sub(1).map_or(0, |i| strip.ends[i]);
        Some(&strip.rows[usize::from(from)..usize::from(strip.ends[covered.end - 1])])
    }

    #[inline]
    pub fn at(&mut self, vm: &Vm, pos: Coord) -> Option<&mut Tile> {
        let &turf = vm.grid.get(&pos)?;
        self.at_turf(vm, turf, pos)
    }

    #[inline]
    pub fn at_turf(&mut self, vm: &Vm, turf: ObjId, pos: Coord) -> Option<&mut Tile> {
        let i = Self::at_turf_idx(&mut self.indices, &mut self.tiles, self.pass, self.full_pass, vm, turf, pos)?;
        Some(&mut self.tiles[i])
    }

    fn at_turf_idx(
        indices: &mut Vec<u32>,
        tiles: &mut Vec<Tile>,
        pass: u64,
        full_pass: u64,
        vm: &Vm,
        turf: ObjId,
        pos: Coord,
    ) -> Option<usize> {
        let slot = turf.0 as usize;
        let index = indices
            .get(slot)
            .map(|&i| i as usize)
            .filter(|&i| tiles.get(i).is_some_and(|entry| entry.turf == turf));
        let index = match index {
            Some(i) if tiles[i].pass == pass => {
                tiles[i].full_pass = full_pass;
                return Some(i);
            }
            Some(i) => i,
            None => {
                if indices.len() <= slot {
                    indices.resize(slot + 1, u32::MAX);
                }
                let i = tiles.len();
                indices[slot] = i as u32;
                tiles.push(Tile {
                    turf,
                    pass,
                    full_pass,
                    atoms_rev: 1,
                    atoms: Vec::new(),
                    multi: false,
                    slots: [TileDrawnSlot::new(), TileDrawnSlot::new()],
                    last_slot: 0,
                });
                i
            }
        };
        let entry = &mut tiles[index];
        entry.pass = pass;
        entry.full_pass = full_pass;
        let Some(tile) = vm.obj(turf) else {
            entry.atoms.clear();
            for s in &mut entry.slots {
                s.drawn.clear();
                s.key = None;
                s.flat_valid = false;
                s.rev = s.rev.wrapping_add(1).max(1);
            }
            entry.multi = false;
            entry.atoms_rev = entry.atoms_rev.wrapping_add(1).max(1);
            return None;
        };
        let has_multi = !vm.ext.bound_locs.is_empty();
        let mut same = !entry.atoms.is_empty();
        let mut multi_any = false;

        // First atom is the turf itself (needs area stamp).
        {
            let stamp = proof::Stamp::of(vm, tile);
            let a = entry.atoms.get_mut(0);
            if a.as_ref().is_some_and(|old| old.id == turf && stamp.reusable() && old.stamp == stamp) {
                let cached = a.unwrap();
                if cached.multi || cached.x != pos.0 || cached.y != pos.1 {
                    same = false;
                    cached.multi = false;
                    cached.x = pos.0;
                    cached.y = pos.1;
                    cached.row = None;
                    cached.row_pass = 0;
                }
            } else {
                same = false;
                let kind = tile.kind;
                let rank = match kind {
                    Kind::Turf => 0,
                    Kind::Obj => 1,
                    _ => 2,
                };
                let invisibility = tile.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
                let new = Candidate {
                    id: turf,
                    x: pos.0,
                    y: pos.1,
                    rank,
                    kind,
                    multi: false,
                    stamp,
                    invisibility,
                    glide: if rank > 0 { wire_glide(tile) } else { 0.0 },
                    row_pass: 0,
                    row: None,
                };
                match a {
                    Some(cached) => *cached = new,
                    None => entry.atoms.push(new),
                }
            }
        }
        let mut n = 1;

        // Remaining atoms are movables in `tile.contents` (never turfs).
        for id in tile.contents.iter() {
            let Some(o) = vm.obj(id) else { continue };
            let stamp = proof::Stamp::of_non_turf(o);
            let multi = has_multi && vm.ext.bound_locs.contains_key(&id);
            multi_any |= multi;
            let (ax, ay, _) = if multi { vm.coords(id).unwrap_or(pos) } else { pos };
            let a = entry.atoms.get_mut(n);
            if a.as_ref().is_some_and(|old| old.id == id && stamp.reusable() && old.stamp == stamp) {
                let cached = a.unwrap();
                if cached.multi != multi || cached.x != ax || cached.y != ay {
                    same = false;
                    cached.multi = multi;
                    cached.x = ax;
                    cached.y = ay;
                    cached.row = None;
                    cached.row_pass = 0;
                }
            } else {
                same = false;
                let kind = o.kind;
                let rank = match kind {
                    Kind::Turf => 0,
                    Kind::Obj => 1,
                    _ => 2,
                };
                let invisibility = o.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
                let new = Candidate {
                    id,
                    x: ax,
                    y: ay,
                    rank,
                    kind,
                    multi,
                    stamp,
                    invisibility,
                    glide: if rank > 0 { wire_glide(o) } else { 0.0 },
                    row_pass: 0,
                    row: None,
                };
                match a {
                    Some(cached) => *cached = new,
                    None => entry.atoms.push(new),
                }
            }
            n += 1;
        }
        if entry.atoms.len() != n {
            same = false;
            entry.atoms.truncate(n);
        }
        entry.multi = multi_any;
        if !same {
            entry.atoms_rev = entry.atoms_rev.wrapping_add(1).max(1);
            for s in &mut entry.slots {
                s.key = None;
                s.flat_valid = false;
            }
        }
        Some(index)
    }
}
