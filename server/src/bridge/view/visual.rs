use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Member {
    Turf(u32),
    Entity(u8, u32),
}

pub(super) fn members(r: &mut Reader) -> Result<Vec<Member>> {
    let count = usize::from(r.word()?);
    if count > MAX_LAYER_REFS {
        return Err("visual contents list exceeds the appearance limit");
    }
    (0..count)
        .map(|_| {
            let kind = r.byte()?;
            let id = r.id()?;
            Ok(match kind {
                1 => Member::Turf(id),
                2 | 3 => Member::Entity(kind - 1, id),
                _ => return Err("unsupported visual contents member"),
            })
        })
        .collect()
}

enum Owner {
    Turf([u16; 3]),
    Entity(u8, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Placement {
    pub host: u64,
    pub location: Option<[u16; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Pick {
    pub kind: u8,
    pub reference: u32,
    pub location: Option<[u16; 2]>,
}

#[derive(Default, PartialEq)]
pub(super) struct Picks {
    next: u64,
    ids: BTreeMap<(u64, u64), u64>,
    pub entries: BTreeMap<u64, Pick>,
}

impl Picks {
    pub(super) fn after(previous: Option<&Self>) -> Self {
        Self {
            next: previous.map_or(0, |picks| picks.next),
            ..Self::default()
        }
    }

    fn insert(&mut self, previous: Option<&Self>, host: u64, member: u64, pick: Pick) -> u64 {
        let key = (host, member);
        let id = if let Some(&id) = self
            .ids
            .get(&key)
            .or_else(|| previous.and_then(|picks| picks.ids.get(&key)))
        {
            id
        } else {
            self.next += 1;
            (8u64 << 48) | self.next
        };
        self.ids.insert(key, id);
        self.entries.insert(id, pick);
        id
    }
}

pub(super) fn turf_ref(world: [u16; 2], [x, y, z]: [u16; 3]) -> Option<u32> {
    let [width, height] = world.map(u64::from);
    u32::try_from((u64::from(z) * height + u64::from(y)) * width + u64::from(x)).ok()
}

impl MapView {
    pub(super) fn apply_visual_contents(&mut self, r: &mut Reader) -> Result<()> {
        let count = usize::from(r.word()?);
        if count > usize::from(MAX_SIDE).pow(2) {
            return Err("too many visual contents edits");
        }
        let mut edits = Vec::with_capacity(count);
        for _ in 0..count {
            let owner = match r.byte()? {
                1 => {
                    let pos = [r.word()?, r.word()?, r.word()?];
                    r.id()?; // Turf appearance is also provided by the grid.
                    Owner::Turf(pos)
                }
                kind @ (2 | 3) => Owner::Entity(kind - 1, r.id()?),
                _ => return Err("unsupported visual contents owner"),
            };
            edits.push((owner, members(r)?));
        }
        r.end()?;

        for (owner, members) in edits {
            match owner {
                Owner::Turf(pos) => {
                    if members.is_empty() {
                        self.turf_visual.remove(&pos);
                    } else if self.turf_visual.len() < usize::from(MAX_SIDE).pow(2)
                        || self.turf_visual.contains_key(&pos)
                    {
                        self.turf_visual.insert(pos, members);
                    }
                }
                Owner::Entity(kind, id) => {
                    if let Some(entity) = self.entities.get_mut(&(kind, id)) {
                        entity.visual = members;
                    }
                }
            }
        }
        self.dirty = true;
        Ok(())
    }

    pub(super) fn append_visual<'a>(
        &self,
        layers: &mut LayerView<'_, impl FnMut(u32) -> Option<&'a str>>,
        visual: &[Member],
        parent: &mut Value,
        ancestors: &mut Vec<Member>,
        placement: Placement,
        picks: &mut Picks,
    ) {
        if ancestors.len() >= MAX_LAYER_DEPTH {
            return;
        }
        let turf_anchor = visual
            .iter()
            .filter_map(|member| match *member {
                Member::Turf(id) => self.visual_turf(id).map(|(pos, _)| [pos[0], pos[1]]),
                _ => None,
            })
            .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1])]);
        for &member in visual {
            if layers.remaining == 0 || layers.bytes < 768 {
                break;
            }
            layers.remaining -= 1;
            if ancestors.contains(&member) {
                continue;
            }
            let (app_id, entity, pos, children) = match member {
                Member::Entity(kind, id) => {
                    let Some(entity) = self.entities.get(&(kind, id)) else {
                        continue;
                    };
                    let Some(app_id) = entity.app else { continue };
                    (app_id, Some(entity), None, entity.visual.as_slice())
                }
                Member::Turf(id) => {
                    let Some((pos, app)) = self.visual_turf(id) else {
                        continue;
                    };
                    let children = self.turf_visual.get(&pos).map_or(&[][..], Vec::as_slice);
                    (app, None, Some(pos), children)
                }
            };
            layers.watched.insert(app_id);
            let Some(app) = self.apps.get(&app_id) else {
                continue;
            };
            let flags = app.vis_flags;
            if flags & 128 != 0 || !app.visible_to(self.see_invisible) {
                continue;
            }
            layers.bytes -= 768;
            let mut child =
                layers.render(app_id, app, entity.and_then(|e| e.dir).unwrap_or(app.dir));
            if let (Member::Entity(kind, reference), Some(entity)) = (member, entity) {
                if entity.particles.is_some() {
                    entity.append_particles(&mut child, &mut layers.icon);
                    child["oid"] = browser_id(kind, entity.serial, reference).into();
                }
            }
            if let Some(pixel) = entity.and_then(|e| e.pixel) {
                for (field, offset) in ["x", "y", "w", "z"].into_iter().zip(pixel) {
                    child[field] = offset.into();
                }
            }
            if let (Some([x, y, _]), Some([left, bottom])) = (pos, turf_anchor) {
                child["x"] = (i32::from(app.offset[0]) + i32::from(x - left) * 32).into();
                child["y"] = (i32::from(app.offset[1]) + i32::from(y - bottom) * 32).into();
            }
            for (mask, field) in [(1, "i"), (2, "s"), (4, "d"), (16, "p")] {
                if flags & mask != 0 {
                    let value = parent.get(field).cloned();
                    let fields = child.as_object_mut().unwrap();
                    match value {
                        Some(value) => {
                            fields.insert(field.into(), value);
                        }
                        None => {
                            fields.remove(field);
                        }
                    }
                }
            }
            if flags & 8 != 0 {
                child["l"] = (-1).into();
            }
            let animation_key = match member {
                Member::Entity(kind, id) => (kind + 1, id),
                Member::Turf(id) => (1, id),
            };
            self.append_animation(animation_key, [0; 2], &mut child, layers);
            let mut placement = placement;
            if flags & 32 == 0 {
                let (kind, serial, reference) = match (member, entity, pos) {
                    (Member::Entity(kind, reference), Some(entity), _) => {
                        (kind, entity.serial, reference)
                    }
                    (Member::Turf(_), _, Some([x, y, z])) => {
                        (3, z, u32::from(x) | (u32::from(y) << 16))
                    }
                    _ => unreachable!(),
                };
                let id = if app.mouse == 0 {
                    0
                } else {
                    picks.insert(
                        self.last.as_ref().map(|snap| &snap.visual_picks),
                        placement.host,
                        browser_id(kind, serial, reference),
                        Pick {
                            kind,
                            reference,
                            location: placement.location,
                        },
                    )
                };
                child["vi"] = id.into();
                if id != 0 {
                    placement.host = id;
                }
            }
            let layers_key = if flags & 64 != 0 && (flags & 8 != 0 || app.layer < 0.0) {
                "u"
            } else {
                "o"
            };
            ancestors.push(member);
            self.append_visual(layers, children, &mut child, ancestors, placement, picks);
            ancestors.pop();
            let list = parent
                .as_object_mut()
                .unwrap()
                .entry(layers_key)
                .or_insert_with(|| json!([]));
            list.as_array_mut().unwrap().push(child);
        }
    }

    fn visual_turf(&self, id: u32) -> Option<([u16; 3], u32)> {
        let [width, height] = self.geometry?.world.map(u32::from);
        let grid = self.grid.as_ref()?;
        let z = id / (width * height);
        if z != u32::from(grid.origin[2]) {
            return None;
        }
        let x = (id % width) as u16;
        let y = ((id / width) % height) as u16;
        Some(([x, y, grid.origin[2]], grid.at(x, y)?))
    }
}
