//! What stands on the map as DreamSeeker sees it, worked out once for all native clients.
//! Atoms tell when they change, see `Changed`, so an untouched tile costs a client one comparison.
use super::*;
use crate::fast::HashSet;
use crate::world::view::{Input, ObjTable, Watch};
use dm::objtree::NodeIndex;

pub(in crate::world) const TURF: u8 = 1;
pub(in crate::world) const OBJ: u8 = 2;
pub(in crate::world) const MOB: u8 = 4;
/// The viewer's own mob where nothing else of its tile is seen.
pub(in crate::world) const SELF: u8 = 8;
pub(in crate::world) const ALL: u8 = TURF | OBJ | MOB;

/// Ticks an atom nobody looked at is remembered for.
const IDLE_TICKS: u64 = 1200;

#[derive(Default)]
pub(crate) struct Mirror {
    listener: u64,
    /// A new one means nothing worked out before counts any more.
    pub(super) epoch: u32,
    icon_size: (u16, u16),
    open: bool,
    pass: u32,
    clock: u32,
    swept: u64,
    levels: Vec<Level>,
    records: ObjTable<Record>,
    /// Tiles with inputs that have to be compared every pass.
    polled: Vec<(usize, usize)>,
    animated: HashSet<ObjId>,
    tracks: std::cell::RefCell<HashMap<ObjId, u64>>,
    mouse: HashMap<NodeIndex, (bool, u8)>,
    scratch: Vec<Input>,
}

#[derive(Default)]
struct Level {
    width: usize,
    /// Zero for a tile that has to be looked at again.
    versions: Vec<u32>,
    tiles: Vec<Option<Box<Tile>>>,
}

struct Tile {
    version: u32,
    area: Option<ObjId>,
    rows: Rc<[TileRow]>,
    used: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct TileRow {
    pub id: ObjId,
    pub layer: u8,
    pub stamp: u64,
}

/// Everything about one atom that no client has a say in.
pub(super) struct Record {
    /// Covers the encoded appearance and the placement.
    pub key: u64,
    /// `key` and everything else in here.
    pub stamp: u64,
    pub kind: Kind,
    pub ty: NodeIndex,
    pub flags: u8,
    pub invisibility: f32,
    pub drawable: bool,
    pub has_visuals: bool,
    pub animated: bool,
    pub own_verbs: bool,
    mouse: (bool, u8),
    pub screen_loc: ScreenLoc,
    json: Rc<str>,
    parsed: std::cell::OnceCell<Rc<Parsed>>,
    watch: Watch,
    fresh: bool,
    checked: u32,
    used: u64,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum ScreenLoc {
    Unset,
    Bad,
    At(Rc<str>),
}

/// The parsed look of an atom, before any client's own additions.
pub(super) struct Parsed {
    pub app: NativeAppearance,
    pub name: String,
    pub flags: u8,
    pub offset: [i16; 4],
    pub step: ([i16; 2], u32),
}

impl Mirror {
    pub(crate) fn clear(&mut self) {
        if self.listener != 0 {
            Changed::clear_owners(self.listener);
        }
        *self = Self { epoch: self.epoch.wrapping_add(1), clock: self.clock, listener: self.listener, ..Self::default() };
    }

    /// Everything until `close` sees one state of the world.
    pub(crate) fn open(&mut self, vm: &Vm) {
        if self.listener == 0 {
            static LISTENERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            self.listener = LISTENERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let changed = Changed::take(self.listener);
        if changed.listener != self.listener || self.icon_size != vm.world_icon_size() { self.clear(); }
        if changed.all { self.doubt_everything(); }
        self.icon_size = vm.world_icon_size();
        self.open = true;
        self.pass = self.pass.wrapping_add(1).max(1);
        self.tracks.get_mut().clear();
        for id in changed.ids { self.forget(vm, id); }
        for id in changed.tiles { self.touch(vm, id); }
        for (level, cell) in std::mem::take(&mut self.polled) { self.levels[level].versions[cell] = 0; }
        self.follow_animations(vm);
        self.sweep(vm);
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Zero where there is no tile. The same number always stands for the same rows.
    #[inline]
    pub(super) fn version(&mut self, vm: &mut Vm, at: (i32, i32, i32)) -> u32 {
        let Some((level, cell)) = self.locate(vm, at) else { return 0 };
        match self.levels[level].versions[cell] {
            0 => self.look_again(vm, at, level, cell),
            version => version,
        }
    }

    /// What `version` was asked for.
    pub(super) fn tile(&mut self, vm: &Vm, at: (i32, i32, i32)) -> Option<(Rc<[TileRow]>, Option<ObjId>)> {
        let (level, cell) = self.locate(vm, at)?;
        let tile = self.levels[level].tiles[cell].as_mut()?;
        tile.used = vm.tick_count;
        Some((tile.rows.clone(), tile.area))
    }

    pub(super) fn record(&mut self, vm: &mut Vm, id: ObjId) -> Option<&Record> {
        self.settle(vm, id).then(|| self.known(id)).flatten()
    }

    /// A record this pass has already asked `record` for.
    pub(super) fn known(&self, id: ObjId) -> Option<&Record> {
        self.records.get(id)
    }

    pub(super) fn tracks(&self, vm: &Vm, id: ObjId) -> u64 {
        *self.tracks.borrow_mut().entry(id).or_insert_with(|| animation::chains(vm, id).map_or(0, animation::fingerprint))
    }

    pub(super) fn mouse_tracking(&mut self, vm: &Vm, ty: NodeIndex) -> (bool, u8) {
        vm.type_mouse_tracking(ty, &mut self.mouse)
    }

    fn doubt_everything(&mut self) {
        self.records.for_each_mut(|record| record.fresh = false);
        for level in &mut self.levels { level.versions.fill(0); }
    }

    fn forget(&mut self, vm: &Vm, id: ObjId) {
        if let Some(record) = self.records.get_mut(id) { record.fresh = false; }
        self.touch(vm, id);
    }

    /// Marks every tile `id` stands on.
    fn touch(&mut self, vm: &Vm, id: ObjId) {
        let Some(obj) = vm.obj(id) else { return };
        let mut mark = |(x, y, z): (i32, i32, i32)| {
            let Some(level) = usize::try_from(z).ok().and_then(|z| self.levels.get_mut(z)) else { return };
            let Some(cell) = usize::try_from(x - 1).ok().zip(usize::try_from(y - 1).ok()).map(|(x, y)| y * level.width + x) else { return };
            if let Some(version) = level.versions.get_mut(cell) { *version = 0; }
        };
        if obj.kind == Kind::Turf { mark(obj.xyz); }
        if !obj.kind.is_movable() { return; }
        let others = vm.ext.bound_locs.get(&id).into_iter().flatten().copied();
        for turf in obj.loc.into_iter().chain(others).filter_map(|turf| vm.obj(turf)) {
            if turf.kind == Kind::Turf { mark(turf.xyz); }
        }
    }

    fn follow_animations(&mut self, vm: &Vm) {
        let runs = |id: &ObjId| vm.ext.animations.contains_key(id) || vm.ext.chains.contains_key(id);
        let (mut animated, mut news) = (std::mem::take(&mut self.animated), Vec::new());
        animated.retain(|id| runs(id) || { news.push(*id); false });
        news.extend(vm.ext.animations.keys().chain(vm.ext.chains.keys()).copied().filter(|&id| animated.insert(id)));
        self.animated = animated;
        for id in news { self.forget(vm, id); }
    }

    fn sweep(&mut self, vm: &Vm) {
        let now = vm.tick_count;
        if now.saturating_sub(self.swept) < IDLE_TICKS { return; }
        self.swept = now;
        let recent = |used: u64| now.saturating_sub(used) < IDLE_TICKS;
        for level in &mut self.levels {
            for (version, tile) in level.versions.iter_mut().zip(&mut level.tiles) {
                if tile.as_ref().is_some_and(|tile| !recent(tile.used)) {
                    *tile = None;
                    *version = 0;
                }
            }
        }
        // A tile kept for its version has to keep hearing from what stands on it.
        let standing: HashSet<ObjId> = self.levels.iter().flat_map(|level| level.tiles.iter().flatten())
            .flat_map(|tile| tile.rows.iter().map(|row| row.id)).collect();
        self.records.retain(|id, record| vm.obj(id).is_some() && (recent(record.used) || standing.contains(&id)));
    }

    #[inline]
    fn locate(&mut self, vm: &Vm, (x, y, z): (i32, i32, i32)) -> Option<(usize, usize)> {
        if x < 1 || y < 1 || z < 1 || x > vm.maxx || y > vm.maxy { return None; }
        let (level, width, height) = (z as usize, vm.maxx as usize, vm.maxy as usize);
        if self.levels.get(level).is_none_or(|l| l.width != width || l.versions.len() != width * height) { self.add_level(level, width, height); }
        Some((level, (y - 1) as usize * width + (x - 1) as usize))
    }

    #[cold]
    fn add_level(&mut self, level: usize, width: usize, height: usize) {
        if level >= self.levels.len() { self.levels.resize_with(level + 1, Level::default); }
        self.polled.retain(|&(z, _)| z != level);
        let mut tiles = Vec::new();
        tiles.resize_with(width * height, || None);
        self.levels[level] = Level { width, versions: vec![0; width * height], tiles };
    }

    fn look_again(&mut self, vm: &mut Vm, at: (i32, i32, i32), level: usize, cell: usize) -> u32 {
        let Some(&turf) = vm.grid.get(&at) else { return 0 };
        let Some(tile) = vm.obj(turf) else { return 0 };
        let area = tile.loc.filter(|&area| vm.obj(area).is_some_and(|o| o.kind == Kind::Area));
        let ids: smallvec::SmallVec<[ObjId; 8]> = std::iter::once(turf).chain(tile.contents.iter()).collect();
        let (mut rows, mut polled) = (smallvec::SmallVec::<[TileRow; 8]>::new(), false);
        for id in ids {
            let own = if vm.ext.bound_locs.is_empty() || !vm.ext.bound_locs.contains_key(&id) { at } else {
                vm.coords(id).unwrap_or(at)
            };
            let Some(record) = self.record(vm, id) else { continue };
            polled |= !matches!(record.watch, Watch::Told);
            let layer = match record.kind { Kind::Turf => TURF, Kind::Mob => MOB, _ => OBJ };
            let stamp = if own == at { record.stamp } else { hash_of((record.stamp, own)) };
            rows.push(TileRow { id, layer, stamp });
        }
        let level_tiles = &mut self.levels[level];
        let version = match &level_tiles.tiles[cell] {
            Some(old) if old.area == area && *old.rows == *rows => old.version,
            _ => {
                self.clock = self.clock.wrapping_add(1).max(1);
                level_tiles.tiles[cell] = Some(Box::new(Tile { version: self.clock, area, rows: Rc::from(&*rows), used: vm.tick_count }));
                self.clock
            }
        };
        level_tiles.versions[cell] = version;
        if polled { self.polled.push((level, cell)); }
        version
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.records.len()
    }

    #[cfg(test)]
    pub(super) fn is_fresh(&self, id: ObjId) -> bool {
        self.records.get(id).is_some_and(|record| record.fresh)
    }

    /// Works out everything believed to be unchanged and tells what turns out to be stale.
    #[cfg(test)]
    pub(super) fn audit(&mut self, vm: &mut Vm) -> Vec<String> {
        let mut stale = Vec::new();
        let believed: Vec<_> = self.levels.iter().enumerate().flat_map(|(z, level)| {
            level.tiles.iter().enumerate().filter(|&(cell, _)| level.versions[cell] != 0)
                .filter_map(move |(cell, tile)| Some(((cell % level.width) as i32 + 1, (cell / level.width) as i32 + 1, z as i32, tile.as_ref()?.rows.clone())))
        }).collect();
        for (x, y, z, rows) in believed {
            let Some(turf) = vm.grid.get(&(x, y, z)).copied() else { continue };
            let ids: Vec<ObjId> = std::iter::once(turf).chain(vm.obj(turf).unwrap().contents.iter()).collect();
            if !rows.iter().map(|row| row.id).eq(ids.iter().copied()) { stale.push(format!("tile {x},{y},{z} holds {ids:?}")); }
        }
        let fresh: Vec<_> = self.records.iter().filter(|(_, r)| r.checked == self.pass).map(|(id, r)| (id, r.stamp, r.mouse, r.json.clone())).collect();
        for (id, stamp, mouse, json) in fresh {
            let Some(path) = vm.obj(id).map(|o| vm.type_path(o.ty).to_string()) else { stale.push(format!("{id:?} is gone")); continue };
            let real = Record::read(vm, id, mouse);
            if real.stamp != stamp { stale.push(format!("{path} {id:?}\n  was {json}\n  is  {}", real.json)); }
        }
        stale
    }

    fn settle(&mut self, vm: &mut Vm, id: ObjId) -> bool {
        let pass = self.pass;
        if let Some(record) = self.records.get_mut(id) {
            record.used = vm.tick_count;
            if record.fresh && (record.checked == pass || record.watch.holds(vm, id, &mut self.scratch)) {
                record.checked = pass;
                return true;
            }
        }
        let Some(ty) = vm.obj(id).map(|o| o.ty) else {
            self.records.remove(id);
            return false;
        };
        let mouse = self.mouse_tracking(vm, ty);
        let mut record = Record::read(vm, id, mouse);
        record.checked = pass;
        // The parse outlives changes that end up looking the same.
        if let Some(old) = self.records.get_mut(id).filter(|old| old.key == record.key) { record.parsed = std::mem::take(&mut old.parsed); }
        self.records.insert(id, record);
        true
    }
}

impl Record {
    fn read(vm: &mut Vm, id: ObjId, mouse: (bool, u8)) -> Self {
        // Watch last, reading may build lists and icons of its own.
        let json = visual::serialize(vm, id);
        let watch = Watch::start(vm, id);
        let has_visuals = visual::has_contents(vm, id);
        let drawable = json.is_some() || has_visuals;
        let json = json.unwrap_or_else(|| visual::blank(vm, id));
        let obj = vm.obj(id).unwrap();
        let (kind, ty) = (obj.kind, obj.ty);
        let invisibility = raw_invisibility(vm, id);
        let flags = native_flags(vm, id);
        let animated = animation::chains(vm, id).is_some();
        let verbs = match obj.vars.get_sym(sym::VERBS) {
            Some(Value::List(_)) => Some(verb_list_hash(vm, id)),
            _ => None,
        };
        let screen_loc = match obj.vars.get_sym(sym::SCREEN_LOC) {
            None | Some(Value::Null) => ScreenLoc::Unset,
            Some(Value::Text(loc)) if !loc.as_str().contains('\0') => ScreenLoc::At(Rc::from(loc.as_str())),
            _ => ScreenLoc::Bad,
        };
        let vis_flags = obj.vars.get_sym(sym::VIS_FLAGS).and_then(Value::as_num).map(f32::to_bits);
        let (glide, movement) = native_motion(vm, id);
        let key = hash_of((
            (json.as_bytes(), vm.view_name(id, None).as_ref(), vis_flags, glide.to_bits(), movement),
            (native_cursors(vm, id), vm.filter_numbers(id), native_luminosity(vm, id), vm.appearance_has_explicit_dir(id)),
            (native_step(vm, id, f32::from(vm.world_icon_size().0)), native_raw_pixel_offsets(vm, id).map(|o| o.map(f32::to_bits))),
            (mouse, flags, invisibility as u8, kind == Kind::Area, kind.is_movable()),
        ));
        let stamp = hash_of((key, kind as u8, ty, invisibility.to_bits(), drawable, has_visuals, animated, verbs, &screen_loc));
        Self { key, stamp, kind, ty, flags, invisibility, drawable, has_visuals, animated, own_verbs: verbs.is_some(), mouse, screen_loc,
            json, parsed: Default::default(), watch, fresh: true, checked: 0, used: vm.tick_count }
    }

    /// Whether the client needs it once the player may see it.
    pub(super) fn matters(&self) -> bool {
        self.drawable || self.animated || self.shades() || matches!(self.kind, Kind::Turf | Kind::Area)
    }

    /// Opaque and luminous objects decide what is hidden or dark, even while invisible themselves.
    pub(super) fn shades(&self) -> bool {
        self.flags & !6 != 0
    }

    pub(super) fn parsed(&self, vm: &Vm, id: ObjId) -> &Rc<Parsed> {
        self.parsed.get_or_init(|| {
            let icon_size = vm.world_icon_size();
            let mut app = parse_appearance_with_defaults(&self.json, false, icon_size);
            set_filter_numbers(&mut app, &vm.filter_numbers(id));
            app.invisibility = self.invisibility as u8;
            app.vis_flags = vm.obj(id).and_then(|o| o.vars.get_sym(sym::VIS_FLAGS)).and_then(Value::as_num).unwrap_or(0.) as u16;
            app.luminosity = native_luminosity(vm, id);
            (app.mouse_track, app.mouse_flags) = self.mouse;
            app.cursors = native_cursors(vm, id);
            (app.glide_size, app.movement_flags) = native_motion(vm, id);
            let mut parsed = Parsed { name: vm.view_name(id, None).into_owned(), flags: self.flags, offset: [0; 4], step: streams::DEFAULT_STEP, app };
            if parsed.app.invisibility != 0 { parsed.flags &= !4; }
            if self.kind.is_movable() {
                if let Some([x, y, w, z]) = native_raw_pixel_offsets(vm, id) {
                    (parsed.app.pixel_x, parsed.app.pixel_y, parsed.app.pixel_w, parsed.app.pixel_z) = (x, y, w, z);
                }
                parsed.offset = pixel_offsets(&parsed.app);
                parsed.step = native_step(vm, id, f32::from(icon_size.0));
            }
            Rc::new(parsed)
        })
    }

    pub(super) fn json(&self) -> &str {
        &self.json
    }

    #[cfg(test)]
    pub(super) fn shared_json(&self) -> Rc<str> {
        self.json.clone()
    }
}

/// The entries of an own `verbs` list, or the type for an atom without one.
pub(super) fn verb_list_hash(vm: &Vm, id: ObjId) -> u64 {
    let Some(obj) = vm.obj(id) else { return 0 };
    let mut h = foldhash::fast::FixedState::default().build_hasher();
    obj.ty.hash(&mut h);
    if let Some(Value::List(list)) = obj.vars.get_sym(sym::VERBS) {
        for item in &list.borrow().items {
            if let Value::ProcRef(verb) = item { (verb.ty, verb.name.as_ref()).hash(&mut h); }
        }
    }
    h.finish()
}

pub(super) fn hash_of(value: impl std::hash::Hash) -> u64 {
    foldhash::fast::FixedState::default().hash_one(value)
}
