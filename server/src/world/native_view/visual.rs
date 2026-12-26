//! Stock 516 visual references are independent atoms, including nullspace
//! movables and turfs beyond the regular grid window.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Member = (u8, u32);

pub(super) fn turf_reference(vm: &Vm, (x, y, z): (i32, i32, i32)) -> Option<u32> {
    if x < 1 || y < 1 || z < 1 || x > vm.maxx || y > vm.maxy {
        return None;
    }
    let layer = i64::from(z - 1) * i64::from(vm.maxy) + i64::from(y - 1);
    u32::try_from(layer.checked_mul(i64::from(vm.maxx))? + i64::from(x - 1)).ok()
}

fn contents(vm: &Vm, id: ObjId) -> Option<ListRef> {
    vm.vis_contents_lists.get(&id).cloned().or_else(|| {
        match vm.obj(id)?.vars.get_sym(sym::VIS_CONTENTS)? {
            Value::List(l) => Some(l.clone()),
            _ => None,
        }
    })
}

fn has_contents(vm: &Vm, id: ObjId) -> bool {
    contents(vm, id).is_some_and(|l| !l.borrow().items.is_empty())
}

/// The browser serializes visual children into the parent's layer arrays.
/// Rebuild just the two ordinary arrays when native membership supplies the
/// visual children separately. Also recover ordinary layers beyond the
/// browser's per-appearance display limit.
pub(super) fn appearance(
    vm: &mut Vm,
    id: ObjId,
    pass: &mut HashMap<ObjId, Option<Rc<str>>>,
) -> Option<Rc<str>> {
    let mut cache = std::mem::take(&mut vm.caches.native_appearances);
    let known = cache.get(vm, id);
    #[cfg(test)]
    if let Some(known) = &known {
        assert_eq!(known, &serialize(vm, id), "stale appearance of {id:?}");
    }
    // Looks that depend on the clock are only shared within a pass.
    let json = known.or_else(|| pass.get(&id).cloned()).unwrap_or_else(|| {
        let fresh = serialize(vm, id);
        if !cache.store(vm, id, &fresh) { pass.insert(id, fresh.clone()); }
        fresh
    });
    vm.caches.native_appearances = cache;
    json
}

fn serialize(vm: &mut Vm, id: ObjId) -> Option<Rc<str>> {
    let area = vm.obj(id).filter(|o| o.kind == Kind::Turf).and_then(|o| o.loc).filter(|&area| vm.area_has_visuals(area));
    let raw = match area {
        Some(area) => vm.turf_appearance_without_area(id, area),
        None => vm.appearance_json_str(&Value::Ref(id), None, 0),
    };
    let has_visual = has_contents(vm, id);
    let obj = vm.obj(id)?;
    let layers = [sym::OVERLAYS, sym::UNDERLAYS].map(|k| match obj.vars.get_sym(k) {
        Some(Value::List(l)) => Some(l.clone()),
        _ => None,
    });
    let rebuild_layers = has_visual
        || layers
            .iter()
            .flatten()
            .any(|list| list.borrow().items.len() > crate::appearance::MAX_LAYERS);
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
    if !rebuild_layers && gradient.is_none() {
        return raw;
    }
    let base = raw.unwrap_or_else(|| blank(vm, id));
    let mut app: serde_json::Value = serde_json::from_str(&base).ok()?;
    if rebuild_layers {
        let icon = app["i"].as_str().map(str::to_owned);
        for (key, list) in ["o", "u"].into_iter().zip(layers) {
            let items = list.map(|l| l.borrow().items.clone()).unwrap_or_default();
            let own: Vec<_> = items
                .iter()
                .filter_map(|v| vm.appearance_json(v, icon.as_deref(), 1))
                .collect();
            app[key] = own.into();
        }
    }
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

fn children(vm: &Vm, id: ObjId) -> Vec<(ObjId, Member)> {
    let Some(l) = contents(vm, id) else {
        return Vec::new();
    };
    let list = l.borrow();
    list.items
        .iter()
        .filter_map(|v| {
            let id = v.as_ref()?;
            let obj = vm.obj(id)?;
            let member = match obj.kind {
                Kind::Turf => (1, turf_reference(vm, obj.xyz)?),
                Kind::Mob => (3, id.0),
                kind if kind.is_movable() => (2, id.0),
                _ => return None,
            };
            Some((id, member))
        })
        .take(usize::from(u16::MAX) + 1)
        .collect()
}

#[derive(Default, Hash)]
pub(super) struct Scene {
    pub children: BTreeMap<ObjId, Vec<Member>>,
    pub truncated: bool,
    referenced_turfs: BTreeSet<ObjId>,
}

pub(super) fn collect(
    vm: &mut Vm,
    images: &[images::Image],
    cache: &mut HashMap<ObjId, Option<Rc<str>>>,
    rows: &mut Vec<DrawRow>,
) -> Scene {
    let mut scene = Scene::default();
    // Owners pop from the end, so children reachable from the view are bound before ring-only ones.
    let mut owners: Vec<_> = rows
        .iter()
        .filter(|r| r.ring)
        .chain(rows.iter().filter(|r| !r.ring))
        .map(|r| (r.id, r.ring))
        .chain(images.iter().map(|i| (i.id, false)))
        .filter(|&(id, _)| has_contents(vm, id))
        .collect();
    if owners.is_empty() { return scene; }
    let mut indices: HashMap<_, _> = rows.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
    while let Some((owner, ring)) = owners.pop() {
        let ring = indices.get(&owner).map_or(ring, |&i| rows[i].ring);
        let mut children = children(vm, owner);
        if children.len() > usize::from(u16::MAX) {
            children.truncate(usize::from(u16::MAX));
            scene.truncated = true;
        }
        if !children.is_empty() {
            scene
                .children
                .insert(owner, children.iter().map(|&(_, m)| m).collect());
        }
        let mut add = Vec::new();
        for (id, (kind, _)) in children {
            add.push((id, false));
            if kind == 1 && scene.referenced_turfs.insert(id) {
                add.extend(
                    vm.obj(id)
                        .unwrap()
                        .contents
                        .iter()
                        .filter(|child| vm.obj(*child).is_some_and(|obj| obj.loc == Some(id)))
                        .map(|child| (child, true)),
                );
            }
        }
        for (id, on_turf) in add {
            if let Some(&index) = indices.get(&id) {
                if on_turf && rows[index].visual_only {
                    let (x, y, z) = vm.atom_var_coords(id);
                    (rows[index].x, rows[index].y, rows[index].z) = (x, y, z);
                }
                // Shown by something in view, so it stays as reachable as before the ring existed.
                if !ring && rows[index].ring {
                    rows[index].ring = false;
                    owners.push((id, false));
                }
                continue;
            }
            let Some(obj) = vm.obj(id) else { continue };
            let kind = obj.kind;
            if kind != Kind::Turf && !kind.is_movable() {
                continue;
            }
            let (x, y, z) = if kind == Kind::Turf || on_turf {
                vm.atom_var_coords(id)
            } else {
                (0, 0, 0)
            };
            let flags = native_flags(vm, id);
            let app_json = appearance(vm, id, cache).unwrap_or_else(|| blank(vm, id));
            indices.insert(id, rows.len());
            rows.push(DrawRow {
                id,
                kind,
                x,
                y,
                z,
                rank: 1,
                flags,
                visual_only: true,
                ring,
                invisibility: 0,
                mouse_track: false,
                mouse_flags: 0,
                revision: 0,
                dir: 2,
                offset: [0; 4],
                step: streams::DEFAULT_STEP,
                appearance: 0,
                app_json,
                hud: None,
            });
            owners.push((id, ring));
        }
    }
    scene
}

/// A native binding can have no drawable icon of its own (for example a
/// child inheriting the parent's icon or an image on an iconless host).
pub(super) fn blank(vm: &mut Vm, id: ObjId) -> Rc<str> {
    // A layer can inherit an empty icon. This keeps e.g. filters and
    // transforms even when the browser normally discards an iconless row.
    let mut app = vm
        .serialize_appearance(&Value::Ref(id), Some(""), 1, false)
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

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub(super) enum Owner {
    Turf([u16; 3]),
    Entity(u8, u32, u16),
}

pub(super) type Membership = BTreeMap<Owner, (u32, Vec<Member>)>;

impl Scene {
    pub(super) fn membership(&self, rows: &[DrawRow], wire: &mut wire_ids::WireIds) -> Membership {
        rows.iter()
            .filter_map(|r| {
                let members = self.children.get(&r.id);
                if members.is_none() && !self.referenced_turfs.contains(&r.id) {
                    return None;
                }
                let (owner, app) = match r.kind {
                    Kind::Turf => (
                        Owner::Turf([r.x, r.y, r.z].map(|n| word(n - 1))),
                        r.appearance,
                    ),
                    k if k.is_movable() => {
                        let id = wire.wire(r.id);
                        (Owner::Entity(if k == Kind::Mob { 3 } else { 2 }, id, wire.serial(id)), 0)
                    }
                    _ => return None,
                };
                Some((owner, (app, members.map_or_else(Vec::new, |m| wire_members(m, wire)))))
            })
            .collect()
    }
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
    for (&owner, entry) in current
        .iter()
        .filter(|(k, v)| old.get(k) != Some(*v))
        .chain(old.iter().filter(|(k, _)| !current.contains_key(k)))
    {
        let removed = !current.contains_key(&owner);
        let members = if removed { &[][..] } else { &entry.1 };
        match owner {
            Owner::Turf(pos) => {
                turfs.reserve(13 + members.len() * 5);
                turfs.count += 1;
                let body = &mut turfs.entries;
                body.push(1);
                for v in pos {
                    push_u16(body, v);
                }
                push_u32(body, if removed { 0xffff } else { entry.0 });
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
