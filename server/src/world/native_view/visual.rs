//! Stock 516 visual references are independent atoms, including nullspace
//! movables and turfs beyond the regular grid window.
use super::*;
use crate::fast::HashSet;

pub(super) type Member = (u8, u32);
pub(super) type MemberList = smallvec::SmallVec<[Member; 2]>;

pub(super) fn turf_reference(vm: &Vm, (x, y, z): (i32, i32, i32)) -> Option<u32> {
    if x < 1 || y < 1 || z < 1 || x > vm.maxx || y > vm.maxy {
        return None;
    }
    let layer = i64::from(z - 1) * i64::from(vm.maxy) + i64::from(y - 1);
    u32::try_from(layer.checked_mul(i64::from(vm.maxx))? + i64::from(x - 1)).ok()
}

#[inline]
fn contents_ref(vm: &Vm, id: ObjId) -> Option<&ListRef> {
    vm.vis_contents_lists.get(&id).or_else(|| {
        match vm.obj(id)?.vars.get_sym(sym::VIS_CONTENTS)? {
            Value::List(l) => Some(l),
            _ => None,
        }
    })
}

pub(super) fn has_contents(vm: &Vm, id: ObjId) -> bool {
    contents_ref(vm, id).is_some_and(|l| !l.borrow().items.is_empty())
}

pub(super) fn serialize(vm: &mut Vm, id: ObjId) -> Option<Rc<str>> {
    let raw = vm.own_appearance_json(id, None, 0);
    let obj = vm.obj(id)?;
    // The shared JSON writer includes gradients with a color space. A plain
    // DM list also has a wire representation (RGB), with ordered color stops.
    let gradient = obj
        .vars
        .get_sym(sym::PARTICLES)
        .and_then(Value::as_ref)
        .and_then(|id| vm.obj(id))
        .and_then(|p| p.vars.get(&vm.syms, "gradient"))
        .and_then(|v| {
            if let Value::List(list) = v {
                Some(list.clone())
            } else {
                None
            }
        });
    if gradient.is_none() {
        return raw;
    }
    let base = raw.unwrap_or_else(|| blank(vm, id));
    let mut app: serde_json::Value = serde_json::from_str(&base).ok()?;
    if let Some(list) = gradient {
        if app["particles"].is_object() && app["particles"]["gradient"].is_null() {
            app["particles"]["gradient"] = list
                .borrow()
                .items
                .iter()
                .filter_map(|v| match v {
                    Value::Num(n) => Some((*n).into()),
                    Value::Text(text) => Some(text.as_str().into()),
                    _ => None,
                })
                .collect::<Vec<serde_json::Value>>()
                .into();
        }
    }
    Some(Rc::from(app.to_string()))
}

fn fill_children(vm: &Vm, id: ObjId, out: &mut Vec<(ObjId, Member)>) {
    out.clear();
    let Some(l) = contents_ref(vm, id) else {
        return;
    };
    let list = l.borrow();
    let limit = usize::from(u16::MAX) + 1;
    for v in &list.items {
        let Some(child_id) = v.as_ref() else { continue };
        let Some(obj) = vm.obj(child_id) else { continue };
        let member = match obj.kind {
            Kind::Turf => match turf_reference(vm, obj.xyz) {
                Some(r) => (1, r),
                None => continue,
            },
            Kind::Mob => (3, child_id.0),
            kind if kind.is_movable() => (2, child_id.0),
            _ => continue,
        };
        out.push((child_id, member));
        if out.len() == limit {
            break;
        }
    }
}

pub(super) fn children(vm: &Vm, id: ObjId) -> Vec<(ObjId, Member)> {
    let mut out = Vec::new();
    fill_children(vm, id, &mut out);
    out
}

#[derive(Default)]
pub(super) struct Scene {
    pub children: HashMap<ObjId, MemberList>,
    pub truncated: bool,
    /// Atoms followed that had nothing to show, one of them gaining something makes a new scene.
    childless: Vec<ObjId>,
    referenced_turfs: HashSet<ObjId>,
}

impl Scene {
    #[inline]
    pub(super) fn has_owner(&self, id: ObjId) -> bool {
        self.children.contains_key(&id) || self.referenced_turfs.contains(&id)
    }

    #[inline]
    pub(super) fn referenced_turfs(&self) -> &HashSet<ObjId> {
        &self.referenced_turfs
    }

    /// Whether every list this was made from still says the same.
    pub(super) fn holds(&self, vm: &Vm) -> bool {
        let mut now = Vec::new();
        !self.truncated
            && self.childless.iter().all(|&id| {
                fill_children(vm, id, &mut now);
                now.is_empty()
            })
            && self.children.iter().all(|(&id, members)| {
                fill_children(vm, id, &mut now);
                now.iter().map(|(_, member)| member).eq(members)
            })
    }
}

/// Follows vis_contents from everything shown and adds what stands nowhere in sight to `extras`.
pub(super) fn collect(
    vm: &mut Vm,
    images: &[images::Image],
    mirror: &mut mirror::Mirror,
    known: &known::Known,
    extras: &mut HashMap<ObjId, known::Extra>,
) -> Scene {
    let mut owners: Vec<_> = known.owners()
        .chain(extras.keys().copied().filter(|&id| !known.on_map(id) && mirror.known(id).is_some_and(|r| r.has_visuals)))
        .chain(images.iter().map(|image| image.id).filter(|&id| has_contents(vm, id)))
        .collect();
    let mut scene = Scene {
        children: HashMap::with_capacity_and_hasher(owners.len(), Default::default()),
        truncated: false,
        childless: Vec::new(),
        referenced_turfs: HashSet::default(),
    };
    let mut children_buf: Vec<(ObjId, Member)> = Vec::new();
    let mut add_buf: Vec<(ObjId, bool)> = Vec::new();
    while let Some(owner) = owners.pop() {
        if scene.children.contains_key(&owner) { continue; }
        fill_children(vm, owner, &mut children_buf);
        if children_buf.len() > usize::from(u16::MAX) {
            children_buf.truncate(usize::from(u16::MAX));
            scene.truncated = true;
        }
        if children_buf.is_empty() {
            scene.childless.push(owner);
            continue;
        }
        let mut members = MemberList::with_capacity(children_buf.len());
        add_buf.clear();
        for &(id, member) in &children_buf {
            members.push(member);
            add_buf.push((id, false));
            if member.0 == 1 && scene.referenced_turfs.insert(id) {
                add_buf.extend(standing_on(vm, id).map(|child| (child, true)));
            }
        }
        scene.children.insert(owner, members);
        for &(id, on_turf) in &add_buf {
            if known.on_map(id) { continue; }
            let known_extra = extras.get(&id).map(|extra| extra.screen_loc.is_some());
            if known_extra == Some(true) || (known_extra.is_some() && !on_turf) { continue; }
            let Some(record) = mirror.record(vm, id) else { continue };
            if record.kind != Kind::Turf && !record.kind.is_movable() { continue; }
            if known_extra.is_none() {
                if record.has_visuals { owners.push(id) } else { scene.childless.push(id) }
            }
            let at = if record.kind == Kind::Turf || on_turf { vm.atom_var_coords(id) } else { (0, 0, 0) };
            extras.insert(id, known::Extra { screen_loc: None, at });
        }
    }
    scene
}

/// The atoms on a turf that move along with it when it is shown elsewhere.
pub(super) fn standing_on(vm: &Vm, turf: ObjId) -> impl Iterator<Item = ObjId> + '_ {
    vm.obj(turf).into_iter().flat_map(|tile| tile.contents.iter()).filter(move |&id| vm.obj(id).is_some_and(|o| o.loc == Some(turf)))
}

/// A native binding can have no drawable icon of its own (for example a
/// child inheriting the parent's icon or an image on an iconless host).
pub(super) fn blank(vm: &mut Vm, id: ObjId) -> Rc<str> {
    // A layer can inherit an empty icon. This keeps e.g. filters and
    // transforms even when the browser normally discards an iconless row.
    let mut app = vm
        .own_appearance_json(id, Some(""), 1)
        .and_then(|raw| {
            serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&raw).ok()
        })
        .unwrap_or_default();
    if let Some(o) = vm.obj(id) {
        for (sym, key) in [(sym::DIR, "d"), (sym::MOUSE_OPACITY, "m")] {
            if let Some(Value::Num(value)) = o.vars.get_sym(sym) {
                app.insert(key.into(), (*value).into());
            }
        }
    }
    Rc::from(serde_json::Value::Object(app).to_string())
}

pub(super) fn write_members(body: &mut Vec<u8>, members: &[Member]) {
    push_u16(body, u16::try_from(members.len()).unwrap());
    for &(kind, reference) in members {
        body.push(kind);
        push_u32(body, reference);
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy)]
pub(super) enum Owner {
    Turf([u16; 3]),
    Entity(u8, u32, u16),
}

pub(super) type Membership = HashMap<Owner, (u32, MemberList)>;

impl Scene {
    pub(super) fn membership(&self, vm: &Vm, known: &known::Known, wire: &mut wire_ids::WireIds) -> Membership {
        let cap = self.children.len() + self.referenced_turfs.len();
        let mut out = HashMap::with_capacity_and_hasher(cap, Default::default());
        let owners = self.children.keys().chain(self.referenced_turfs.iter().filter(|id| !self.children.contains_key(id)));
        for &id in owners {
            let Some(look) = known.get(id).and_then(|atom| atom.look.as_ref()) else { continue };
            let Some(obj) = vm.obj(id) else { continue };
            let (owner, app) = if obj.kind == Kind::Turf {
                let (x, y, z) = obj.xyz;
                (Owner::Turf([x, y, z].map(|n| word(n - 1))), look.appearance)
            } else {
                let entity = wire.wire(id);
                (Owner::Entity(if obj.kind == Kind::Mob { 3 } else { 2 }, entity, wire.serial(entity)), 0)
            };
            let members = self.children.get(&id).map_or_else(MemberList::new, |m| wire_members_list(m, wire));
            out.insert(owner, (app, members));
        }
        out
    }
}

pub(super) fn wire_members_list(members: &[Member], wire: &mut wire_ids::WireIds) -> MemberList {
    let mut out = MemberList::with_capacity(members.len());
    for &(kind, reference) in members {
        out.push(match kind {
            2 | 3 => (kind, wire.wire(ObjId(reference))),
            _ => (kind, reference),
        });
    }
    out
}

pub(super) fn wire_members(members: &[Member], wire: &mut wire_ids::WireIds) -> Vec<Member> {
    members.iter().map(|&(kind, reference)| match kind {
        2 | 3 => (kind, wire.wire(ObjId(reference))),
        _ => (kind, reference),
    }).collect()
}

const MAX_TURF_BYTES: usize = 32 * 1024;

/// Type 216, the vis_contents of any number of turfs in one message.
#[derive(Default)]
pub(super) struct TurfVisuals {
    count: u16,
    entries: Vec<u8>,
    frames: Vec<(u16, Vec<u8>)>,
}

impl TurfVisuals {
    pub(super) fn finish(mut self, frames: &mut Vec<(u16, Vec<u8>)>) {
        self.flush();
        frames.append(&mut self.frames);
    }

    fn reserve(&mut self, extra: usize) {
        let filled = self.count != 0 && self.entries.len().saturating_add(extra) > MAX_TURF_BYTES;
        if filled || self.count == u16::MAX {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.count == 0 { return; }
        let mut body = std::mem::take(&mut self.count).to_le_bytes().to_vec();
        body.append(&mut self.entries);
        self.frames.push((216, body));
    }
}

pub(super) fn update(
    old: &Membership, current: &Membership, placed: impl Fn(u32) -> bool, objects: &mut streams::Stream, mobs: &mut streams::Stream,
    turfs: &mut TurfVisuals,
) {
    let mut diff: Vec<(Owner, Option<&(u32, MemberList)>)> = Vec::new();
    for (&owner, entry) in current {
        if old.get(&owner) != Some(entry) {
            diff.push((owner, Some(entry)));
        }
    }
    for &owner in old.keys() {
        if !current.contains_key(&owner) {
            diff.push((owner, None));
        }
    }
    if diff.is_empty() {
        return;
    }
    if diff.len() > 1 {
        diff.sort_unstable_by_key(|&(owner, entry)| (entry.is_none(), owner));
    }
    for (owner, entry) in diff {
        let members: &[Member] = match entry {
            Some((_, members)) => members.as_slice(),
            None => &[],
        };
        match owner {
            Owner::Turf(pos) => {
                turfs.reserve(13 + members.len() * 5);
                turfs.count += 1;
                let body = &mut turfs.entries;
                body.push(1);
                for v in pos {
                    push_u16(body, v);
                }
                push_u32(body, match entry {
                    Some((app, _)) => *app,
                    None => 0xffff,
                });
                write_members(body, members);
            }
            Owner::Entity(_, id, _) if !placed(id) => {}
            Owner::Entity(kind, id, serial) => {
                let mut body = Vec::new();
                write_members(&mut body, members);
                let stream = if kind == 3 { &mut *mobs } else { &mut *objects };
                stream.vis_contents(id, serial, &body);
            }
        }
    }
}
