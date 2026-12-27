//! What one client has been told about, kept from view to view so that only differences cost anything.
use super::*;
use super::mirror::{Mirror, TileRow, MOB, SELF, TURF};
use crate::fast::HashSet;

/// An encoded appearance in the client's table.
pub(super) struct Look {
    pub appearance: u32,
    pub dir: u8,
    pub offset: [i16; 4],
    pub step: ([i16; 2], u32),
    pub unsupported: u32,
    /// Everything `appearance` is made of has to stay in the table along with it.
    pub pins: smallvec::SmallVec<[u32; 2]>,
}

/// Something shown for another reason than standing on a tile in sight.
#[derive(Clone, PartialEq)]
pub(super) struct Extra {
    /// Set for a member of `client.screen`.
    pub screen_loc: Option<mirror::ScreenLoc>,
    pub at: (i32, i32, i32),
}

#[derive(Default)]
pub(super) struct Atom {
    tiles: u16,
    noted: u32,
    stamp: u64,
    /// Drawn where it stands. Otherwise it is only there as an extra.
    pub on_map: bool,
    pub look: Option<Rc<Look>>,
    pub placed: Option<streams::Placed>,
    /// What the client was told lies above it on the tile.
    next: Option<ObjId>,
}

/// What a client was told about a movable and what it is told now.
pub(super) type Move = (ObjId, Option<streams::Placed>, Option<streams::Placed>);

#[derive(Default, Clone)]
struct Cell {
    version: u32,
    layers: u8,
    turf: u32,
    area: Option<ObjId>,
    rows: Option<Rc<[TileRow]>>,
}

impl Cell {
    fn shown(&self, mob: ObjId) -> impl Iterator<Item = &TileRow> {
        let layers = self.layers;
        self.rows.iter().flat_map(|rows| rows.iter()).filter(move |row| shows(layers, row, mob))
    }
}

type Rows = smallvec::SmallVec<[TileRow; 16]>;

/// Two states of a tile mostly keep their order, so the search goes on where the last one ended.
fn find<'a>(rows: &'a Rows, near: &mut usize, id: ObjId) -> Option<&'a TileRow> {
    let (before, after) = rows.split_at((*near).min(rows.len()));
    let at = after.iter().position(|row| row.id == id).map(|n| before.len() + n).or_else(|| before.iter().position(|row| row.id == id))?;
    *near = at + 1;
    Some(&rows[at])
}

fn shows(layers: u8, row: &TileRow, mob: ObjId) -> bool {
    row.layer & layers != 0 || (layers & SELF != 0 && row.layer == MOB && row.id == mob)
}

#[derive(Default)]
pub(super) struct Known {
    view: u32,
    window: Option<grid_window::GridWindow>,
    cells: Vec<Cell>,
    atoms: HashMap<ObjId, Atom>,
    extras: HashMap<ObjId, Extra>,
    /// Atoms standing in sight with something in their vis_contents.
    owners: HashSet<ObjId>,
    pub animated: HashSet<ObjId>,
    /// Icons the client could not get yet.
    pub unsettled: HashSet<ObjId>,
    changed: Vec<ObjId>,
    /// Cells whose contents may have a new order.
    piles: Vec<u32>,
}

impl Known {
    pub(super) fn window(&self) -> Option<&grid_window::GridWindow> {
        self.window.as_ref()
    }

    /// The same window with nothing in it told yet.
    #[cfg(test)]
    pub(super) fn unseen(&self) -> Self {
        Self { window: self.window.clone(), cells: vec![Cell::default(); self.cells.len()], ..Self::default() }
    }

    pub(super) fn len(&self) -> usize {
        self.atoms.len()
    }

    pub(super) fn get(&self, id: ObjId) -> Option<&Atom> {
        self.atoms.get(&id)
    }

    pub(super) fn get_mut(&mut self, id: ObjId) -> Option<&mut Atom> {
        self.atoms.get_mut(&id)
    }

    pub(super) fn is_placed(&self, id: ObjId) -> bool {
        self.atoms.get(&id).is_some_and(|atom| atom.placed.is_some())
    }

    pub(super) fn on_map(&self, id: ObjId) -> bool {
        self.atoms.get(&id).is_some_and(|atom| atom.on_map)
    }

    pub(super) fn has_turf(&self, x: i32, y: i32) -> bool {
        self.window.as_ref().and_then(|window| window.index(x, y)).is_some_and(|at| self.cells[at as usize].turf != 0)
    }

    /// Drawn in some way, `placed` alone may just hold the camera.
    pub(super) fn is_drawn(&self, id: ObjId) -> bool {
        self.atoms.get(&id).is_some_and(|atom| atom.look.is_some())
    }

    pub(super) fn owners(&self) -> impl Iterator<Item = ObjId> + '_ {
        self.owners.iter().copied()
    }

    pub(super) fn extra(&self, id: ObjId) -> Option<&Extra> {
        self.extras.get(&id)
    }

    pub(super) fn extras(&self) -> impl Iterator<Item = (ObjId, &Extra)> {
        self.extras.iter().map(|(&id, extra)| (id, extra))
    }

    pub(super) fn atoms(&self) -> impl Iterator<Item = (ObjId, &Atom)> {
        self.atoms.iter().map(|(&id, atom)| (id, atom))
    }

    pub(super) fn begin(&mut self) {
        self.view = self.view.wrapping_add(1).max(1);
        self.changed.clear();
        self.piles.clear();
        for id in self.unsettled.drain().collect::<Vec<_>>() { self.note(id); }
    }

    pub(super) fn view(&self) -> u32 {
        self.view
    }

    /// `id` gets worked out again in this view.
    pub(super) fn note(&mut self, id: ObjId) {
        let atom = self.atoms.entry(id).or_default();
        if atom.noted != self.view {
            atom.noted = self.view;
            self.changed.push(id);
        }
    }

    pub(super) fn note_all(&mut self) {
        for id in self.atoms.keys().copied().collect::<Vec<_>>() { self.note(id); }
    }

    /// The atoms noted so far, `first` leading.
    pub(super) fn take_changed(&mut self, first: ObjId) -> Vec<ObjId> {
        if let Some(at) = self.changed.iter().position(|&id| id == first) { self.changed[..=at].rotate_right(1); }
        std::mem::take(&mut self.changed)
    }

    /// The client no longer has it. It may still stand unseen on a tile in the window.
    pub(super) fn remove(&mut self, id: ObjId) {
        let Some(atom) = self.atoms.get_mut(&id) else { return };
        if atom.tiles == 0 {
            self.atoms.remove(&id);
        } else {
            (atom.look, atom.placed, atom.next) = (None, None, None);
        }
    }

    /// Takes every tile out again, as if the window had moved away.
    pub(super) fn leave(&mut self, mob: ObjId) {
        for cell in std::mem::take(&mut self.cells) { self.replace(&cell, &Cell::default(), mob); }
        self.window = None;
    }

    /// Goes over the window and picks up every tile that is not as it was.
    pub(super) fn follow(&mut self, vm: &mut Vm, mirror: &mut Mirror, scope: &crate::world::view::NativeScope, window: &grid_window::GridWindow, mob: ObjId) {
        if self.window.as_ref() != Some(window) { self.move_window(window, mob); }
        let z = i32::from(window.origin[2]) + 1;
        for index in 0..self.cells.len() {
            let (x, y) = window.world_index(index);
            let layers = scope.layers(x, y);
            let version = if layers == 0 { 0 } else { mirror.version(vm, (x, y, z)) };
            let cell = &self.cells[index];
            if (cell.version, cell.layers) == (version, layers) { continue; }
            let mut new = Cell { version, layers, turf: cell.turf, ..Cell::default() };
            if let Some((rows, area)) = (version != 0).then(|| mirror.tile(vm, (x, y, z))).flatten() {
                (new.rows, new.area) = (Some(rows), area);
            }
            if !new.shown(mob).any(|row| row.layer == TURF) { new.turf = 0; }
            let old = std::mem::replace(&mut self.cells[index], new.clone());
            self.replace(&old, &new, mob);
            self.piles.push(index as u32);
        }
    }

    fn move_window(&mut self, window: &grid_window::GridWindow, mob: ObjId) {
        let mut old = std::mem::take(&mut self.cells);
        self.cells = vec![Cell::default(); window.len()];
        if let Some(previous) = self.window.replace(window.clone()) {
            for (index, cell) in old.iter_mut().enumerate() {
                let (x, y) = previous.world_index(index);
                let cell = std::mem::take(cell);
                match window.index(x, y).filter(|_| previous.origin[2] == window.origin[2]) {
                    Some(at) => self.cells[at as usize] = cell,
                    None => self.replace(&cell, &Cell::default(), mob),
                }
            }
        }
    }

    fn replace(&mut self, old: &Cell, new: &Cell, mob: ObjId) {
        let (old, new): (Rows, Rows) = (old.shown(mob).copied().collect(), new.shown(mob).copied().collect());
        let mut near = 0;
        for row in &old {
            match find(&new, &mut near, row.id) {
                Some(same) if same.stamp == row.stamp => {}
                Some(_) => self.note(row.id),
                None => {
                    self.note(row.id);
                    self.atoms.get_mut(&row.id).unwrap().tiles -= 1;
                }
            }
        }
        near = 0;
        for row in &new {
            if find(&old, &mut near, row.id).is_some() { continue; }
            self.note(row.id);
            self.atoms.get_mut(&row.id).unwrap().tiles += 1;
        }
    }

    /// DreamSeeker draws a pile in the order of these links, without them upside down.
    pub(super) fn relink(&mut self, vm: &Vm, moves: &[Move], mob: ObjId) -> Vec<(ObjId, Option<ObjId>)> {
        let Some(window) = &self.window else { return Vec::new() };
        let z = window.origin[2] + 1;
        let mut piles: Vec<[u16; 3]> = self.piles.drain(..).map(|at| {
            let (x, y) = window.world_index(at as usize);
            [x as u16, y as u16, z]
        }).collect();
        let spot = |placed: &streams::Placed| (placed.kind, placed.position);
        let mut links: HashMap<ObjId, Option<ObjId>> = HashMap::default();
        for (id, old, new) in moves {
            let (old, new) = (old.as_ref().filter(|p| p.on_map), new.as_ref().filter(|p| p.on_map));
            if old.map(spot) == new.map(spot) { continue; }
            piles.extend([old, new].into_iter().flatten().map(|p| p.position));
            if new.is_some() { links.insert(*id, None); } else if let Some(atom) = self.atoms.get_mut(id) { atom.next = None; }
        }
        piles.sort_unstable();
        piles.dedup();
        for here in piles {
            let at = (here[0].into(), here[1].into(), here[2].into());
            let cell = window.index(at.0, at.1).filter(|_| here[2] == z).map(|index| &self.cells[index as usize]);
            let ids: smallvec::SmallVec<[ObjId; 16]> = match cell {
                Some(cell) => cell.shown(mob).map(|row| row.id).collect(),
                None => vm.grid.get(&at).and_then(|&turf| vm.obj(turf)).into_iter().flat_map(|turf| turf.contents.iter()).collect(),
            };
            for kind in [T_OBJ_POSITION, T_MOB_POSITION] {
                let pile: smallvec::SmallVec<[ObjId; 16]> = ids.iter().copied().filter(|id| {
                    self.atoms.get(id).and_then(|atom| atom.placed).is_some_and(|p| p.on_map && spot(&p) == (kind, here))
                }).collect();
                for (n, id) in pile.iter().enumerate() {
                    let next = pile.get(n + 1).copied();
                    if links.contains_key(id) || self.atoms[id].next != next { links.insert(*id, next); }
                }
            }
        }
        for (id, next) in &links {
            if let Some(atom) = self.atoms.get_mut(id) { atom.next = *next; }
        }
        links.into_iter().collect()
    }

    /// Decides what of the noted atoms is drawn where it stands.
    pub(super) fn settle(&mut self, vm: &mut Vm, mirror: &mut Mirror, mob: ObjId, sight: f32, hosts: &HashSet<ObjId>) {
        for &id in &self.changed {
            let atom = self.atoms.get_mut(&id).unwrap();
            let record = mirror.record(vm, id).filter(|_| atom.tiles != 0);
            let seen = record.is_some_and(|r| r.invisibility <= 0. || r.invisibility <= sight);
            // The camera hangs on the player's own mob, so the client gets it however hidden it is.
            atom.on_map = record.is_some_and(|r| {
                id == mob || r.shades() || (seen && (r.matters() || hosts.contains(&id)))
            });
            let owns = atom.on_map && (seen || id == mob) && record.is_some_and(|r| r.has_visuals);
            if owns { self.owners.insert(id); } else { self.owners.remove(&id); }
        }
    }

    /// New ones are noted in the order of `screen`, objects get their numbers in it.
    pub(super) fn replace_extras(&mut self, mirror: &Mirror, extras: HashMap<ObjId, Extra>, screen: &[ObjId]) {
        let old = std::mem::replace(&mut self.extras, extras);
        let gone: Vec<ObjId> = old.keys().copied().filter(|id| !self.extras.contains_key(id)).collect();
        let mut news: Vec<ObjId> = self.extras.iter().filter(|(id, extra)| {
            old.get(id) != Some(*extra)
                || self.atoms.get(id).is_none_or(|atom| mirror.known(**id).is_none_or(|record| record.stamp != atom.stamp))
        }).map(|(&id, _)| id).collect();
        news.sort_by_cached_key(|id| (screen.iter().position(|member| member == id).unwrap_or(usize::MAX), id.0));
        for id in gone.into_iter().chain(news) { self.note(id); }
    }

    pub(super) fn set_look(&mut self, id: ObjId, stamp: u64, look: Option<Rc<Look>>) {
        let Some(atom) = self.atoms.get_mut(&id) else { return };
        atom.stamp = stamp;
        atom.look = look;
    }

    pub(super) fn set_turf(&mut self, (x, y, z): (i32, i32, i32), appearance: u32) {
        let Some(window) = self.window.as_ref().filter(|w| i32::from(w.origin[2]) + 1 == z) else { return };
        if let Some(at) = window.index(x, y) { self.cells[at as usize].turf = appearance; }
    }

    /// Areas of the tiles in the window, each once.
    pub(super) fn areas(&self) -> Vec<ObjId> {
        let mut areas: Vec<ObjId> = Vec::new();
        let mut last = None;
        for cell in &self.cells {
            if cell.area == last { continue; }
            last = cell.area;
            if let Some(area) = last.filter(|area| !areas.contains(area)) { areas.push(area); }
        }
        areas
    }

    /// Appearance and area of every cell, no area where the turf is hidden.
    pub(super) fn grid(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.cells.iter().map(|cell| (cell.turf, cell.area.filter(|_| cell.turf != 0).map_or(0, |area| area.0)))
    }
}
