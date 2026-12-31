//! Differences alone hide what they forgot, so every view in the tests is held against one made from nothing.
use super::*;
use std::collections::BTreeMap;

/// What a client that applied every frame would hold.
#[derive(Default)]
pub(super) struct Model {
    appearances: HashMap<u32, Vec<u8>>,
    movables: HashMap<(u16, u32), Shown>,
}

#[derive(Debug, Default, PartialEq)]
struct Shown {
    serial: u16,
    /// Position, direction, appearance, pixel offset and step as they travel.
    fields: [Vec<u8>; 5],
}

impl Model {
    fn apply(&mut self, frames: &[(u16, Vec<u8>)], wrong: &mut Vec<String>) {
        for (kind, body) in frames {
            match *kind {
                T_APPEARANCE => { self.appearances.insert(u32::from_le_bytes(body[..4].try_into().unwrap()), body[4..].to_vec()); }
                T_OBJ_POSITION | T_MOB_POSITION => self.apply_movables(*kind, body, wrong),
                _ => {}
            }
        }
    }

    fn apply_movables(&mut self, kind: u16, body: &[u8], wrong: &mut Vec<String>) {
        let (_, sections) = streams::tests::decode(kind, body);
        for (id, serial, _) in &sections[0] {
            if self.movables.remove(&(kind, *id)).is_none_or(|old| old.serial != *serial) { wrong.push(format!("type {kind} removes unknown {id}/{serial}")); }
        }
        for (id, serial, _) in &sections[1] {
            let step = [0u32.to_le_bytes(), 32f32.to_le_bytes()].concat();
            let shown = self.movables.entry((kind, *id)).or_insert_with(|| Shown { serial: *serial, fields: [vec![], vec![], vec![], vec![], step] });
            if shown.serial != *serial { wrong.push(format!("type {kind} reuses {id}/{serial}")); }
        }
        for (field, section) in [1, 3, 4, 5, 7].into_iter().enumerate() {
            for (id, serial, data) in &sections[section] {
                match self.movables.get_mut(&(kind, *id)).filter(|shown| shown.serial == *serial) {
                    Some(shown) => shown.fields[field] = data.clone(),
                    None => wrong.push(format!("type {kind} section {section} names unknown {id}/{serial}")),
                }
            }
        }
    }
}

impl NativeView {
    /// Everything about this view that does not hold, after `frames` were made for it.
    pub(super) fn audit(&mut self, vm: &mut Vm, client: ObjId, mirror: &mut Mirror, strict_los: bool, frames: &[(u16, Vec<u8>)]) -> Vec<String> {
        let mut wrong = Vec::new();
        let mut model = std::mem::take(&mut self.model);
        model.apply(frames, &mut wrong);
        self.compare_client(&model, &mut wrong);
        self.model = model;
        if self.geometry.is_none() { return wrong; }
        let mut fresh = Self {
            geometry: self.geometry, camera: self.camera, viewer: self.viewer, mob: self.mob,
            known: self.known.unseen(),
            verbs: self.verbs.clone(), verb_ids: self.verb_ids.clone(), lists: self.lists.clone(), type_verbs: self.type_verbs.clone(),
            mob_verbs: self.mob_verbs, client_verbs: self.client_verbs,
            mob_verb_ids: self.mob_verb_ids.clone(), client_verb_ids: self.client_verb_ids.clone(),
            ..Self::default()
        };
        vm.native_frames(client, &mut fresh, mirror, strict_los, &mut Laps::new(None));
        let (mut told, real) = (self.told(vm, &mut wrong), fresh.told(vm, &mut Vec::new()));
        for (what, real) in real {
            let told = told.remove(&what).unwrap_or_default();
            if told != real { wrong.push(format!("{what}\n  told {told}\n  real {real}")); }
        }
        wrong.extend(told.into_iter().map(|(what, told)| format!("{what}\n  told {told}\n  real nothing")));
        wrong
    }

    fn compare_client(&self, model: &Model, wrong: &mut Vec<String>) {
        let bodies: HashMap<u32, &[u8]> = self.palette.entries.iter().map(|(body, &id)| (id, &body[4..]))
            .chain(self.palette.superseded.iter().map(|(id, body)| (*id, &body[4..])))
            .collect();
        let looks = self.known.atoms().filter_map(|(_, atom)| atom.look.as_ref()).chain(&self.held);
        let pins = self.sent_anims.values().flat_map(|entry| &entry.pins);
        for id in looks.flat_map(|look| look.pins.iter().chain([&look.appearance])).chain(pins) {
            let held = model.appearances.get(id);
            if held.is_none() || held.map(Vec::as_slice) != bodies.get(id).copied() { wrong.push(format!("appearance {id} is not what the client has")); }
        }
        let mut count = 0;
        for (id, placed) in self.known.atoms().filter_map(|(id, atom)| Some((id, atom.placed?))) {
            count += 1;
            let position = if placed.on_map { placed.position.map(|v| v.saturating_sub(1)) } else { [0xffff; 3] };
            let words = |words: &[u16]| words.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
            let Some((wire, serial)) = self.wire_ref(id) else { wrong.push(format!("{id:?} is placed without a number")); continue };
            let real = Shown { serial, fields: [
                words(&position), vec![placed.dir], placed.appearance.to_le_bytes().to_vec(), words(&placed.offset.map(|v| v as u16)),
                [words(&placed.step.0.map(|v| v as u16)), placed.step.1.to_le_bytes().to_vec()].concat(),
            ] };
            let told = model.movables.get(&(placed.kind, wire));
            if told != Some(&real) { wrong.push(format!("client has {id:?} as {told:?}\n  should be {real:?}")); }
        }
        if count != model.movables.len() { wrong.push(format!("client has {} movables of {count}", model.movables.len())); }
    }

    fn told(&self, vm: &Vm, wrong: &mut Vec<String>) -> BTreeMap<String, String> {
        let keys: HashMap<*const known::Look, u64> = self.looks.iter().map(|(&key, look)| (Rc::as_ptr(look), key)).collect();
        let name = |id: ObjId| format!("{id:?} {}", vm.obj(id).map_or_else(String::new, |o| vm.type_path(o.ty).to_string()));
        let mut told = BTreeMap::new();
        let mut turfs = HashMap::default();
        for (id, atom) in self.known.atoms().filter(|(_, atom)| atom.on_map || atom.look.is_some() || atom.placed.is_some()) {
            let look = atom.look.as_ref();
            if let (Some(look), Some(placed)) = (look, atom.placed) {
                if look.appearance != placed.appearance { wrong.push(format!("{} is placed with another look", name(id))); }
            }
            if let Some(turf) = vm.obj(id).filter(|o| o.kind == Kind::Turf && atom.on_map) { turfs.insert(turf.xyz, look.map_or(0, |look| look.appearance)); }
            let placed = atom.placed.map(|placed| streams::Placed { appearance: 0, ..placed });
            told.insert(name(id), format!("{} {:?} {placed:?}", atom.on_map, look.map(|look| keys.get(&Rc::as_ptr(look)))));
        }
        let window = self.known.window().unwrap();
        for (at, (turf, area)) in self.known.grid().enumerate() {
            let (x, y) = window.world_index(at);
            if turfs.get(&(x, y, i32::from(window.origin[2]) + 1)).copied().unwrap_or(0) != turf { wrong.push(format!("cell {x},{y} shows {turf}")); }
            told.insert(format!("cell {x},{y}"), format!("{} {area}", turf != 0));
        }
        for (id, extra) in self.known.extras() { told.insert(format!("extra {}", name(id)), format!("{:?} {:?}", extra.screen_loc.is_some(), extra.at)); }
        let object = |wire| self.wire.obj(wire);
        told.insert("screen".into(), format!("{:?}", self.screen.iter().map(|member| object(member.id)).collect::<Vec<_>>()));
        for entry in self.sent_anims.values() { told.insert(format!("animation of {}", name(entry.id)), entry.source.to_string()); }
        for (owner, (_, members)) in &self.visual {
            let owner = match owner {
                visual::Owner::Entity(_, wire, _) => format!("{:?}", object(*wire)),
                visual::Owner::Turf(at) => format!("{at:?}"),
            };
            let members: Vec<_> = members.iter().map(|&(kind, id)| if kind == 1 { (kind, Some(ObjId(id))) } else { (kind, object(id)) }).collect();
            told.insert(format!("inside {owner}"), format!("{members:?}"));
        }
        for ((_, id), body) in &self.particles { told.insert(format!("particles of {}", name(*id)), format!("{}", mirror::hash_of(body))); }
        let mut images: Vec<_> = self.images.ids().collect();
        images.sort_by_key(|id| id.0);
        told.insert("images".into(), format!("{images:?}"));
        let mut held: Vec<_> = self.held.iter().map(|look| keys.get(&Rc::as_ptr(look))).collect();
        held.sort();
        told.insert("held".into(), format!("{held:?}"));
        told.insert("anchor".into(), format!("{:?}", self.anchor));
        told
    }
}
