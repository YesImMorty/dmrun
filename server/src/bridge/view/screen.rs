//! Ordered edits to one connection's client.screen. The member carries its
//! screen appearance independently of the movable's map appearance.
use super::*;
use std::collections::VecDeque;

struct Member {
    kind: u8, // object/mob kinds as used by MapView and the click encoder
    reference: u32,
    serial: u16,
    appearance: u32,
}

impl Member {
    fn browser_id(&self) -> u64 {
        // An object may occur simultaneously on the map and on the HUD.
        browser_id(self.kind + 3, self.serial, self.reference)
    }
}

#[derive(Default)]
pub(super) struct Membership {
    entries: VecDeque<Member>,
    desynchronized: bool,
}

impl Membership {
    pub(super) fn uses(&self, appearance: u32) -> bool {
        self.entries.iter().any(|m| m.appearance == appearance)
    }

    pub(super) fn apply(&mut self, body: &[u8]) -> Result<()> {
        if self.desynchronized {
            return Err("screen list awaits a new session");
        }
        let result = self.edits(body);
        if result.is_err() {
            // Future deletes are positional. After a lost edit the indices
            // cannot safely be correlated with the upstream list.
            self.entries.clear();
            self.desynchronized = true;
        }
        result
    }

    fn edits(&mut self, body: &[u8]) -> Result<()> {
        let mut r = Reader(body);
        while !r.0.is_empty() {
            let op = r.byte()?;
            let end = usize::from(r.word()?);
            let consumed = body.len() - r.0.len();
            let mut record = Reader(
                r.take(
                    end.checked_sub(consumed)
                        .ok_or("invalid screen record end")?,
                )?,
            );
            match op {
                1 => {
                    let start = record.id()? as usize;
                    let count = usize::from(record.word()?);
                    let end = start.checked_add(count).ok_or("invalid screen removal")?;
                    if end > self.entries.len() {
                        return Err("invalid screen removal");
                    }
                    self.entries.drain(start..end);
                }
                2 | 3 => {
                    let kind = match record.byte()? {
                        2 => 1,
                        3 => 2,
                        _ => return Err("unsupported screen member kind"),
                    };
                    let member = Member {
                        kind,
                        reference: record.id()?,
                        serial: record.word()?,
                        appearance: record.id()?,
                    };
                    if op == 2 {
                        if self.entries.len() >= MAX_ENTITIES {
                            return Err("screen list limit reached");
                        }
                        self.entries.push_back(member);
                    } else {
                        let mut found = false;
                        for entry in &mut self.entries {
                            if (entry.kind, entry.reference, entry.serial)
                                == (member.kind, member.reference, member.serial)
                            {
                                entry.appearance = member.appearance;
                                found = true;
                            }
                        }
                        if !found {
                            return Err("screen appearance update has no member");
                        }
                    }
                }
                _ => return Err("unsupported screen list edit"),
            }
            record.end()?;
        }
        Ok(())
    }
}

impl MapView {
    fn screen_binding(&self, member: &Member) -> Option<(&Entity, &Appearance)> {
        let entity = self.entities.get(&(member.kind, member.reference))?;
        let app = self.apps.get(&member.appearance)?;
        (entity.serial == member.serial
            && entity.app.is_some()
            && app.visible_to(self.see_invisible)
            && (!app.screen_loc.is_empty() || app.appearance_flags & 128 != 0))
            .then_some((entity, app))
    }

    pub(super) fn append_screen<'a>(
        &self,
        snap: &mut Snapshot,
        layers: &mut LayerView<'_, impl FnMut(u32) -> Option<&'a str>>,
    ) {
        for member in &self.screen.entries {
            let Some((entity, app)) = self.screen_binding(member) else {
                continue;
            };
            let id = member.browser_id();
            if snap.screen.contains_key(&id) {
                continue;
            }
            let mut sprite = layers.render(member.appearance, app, entity.dir.unwrap_or(app.dir));
            entity.place_sprite(app, &mut sprite);
            entity.append_particles(&mut sprite, &mut layers.icon);
            let placement = visual::Placement { host: id, location: None };
            self.append_visual(layers, &entity.visual, &mut sprite, &mut vec![visual::Member::Entity(member.kind, member.reference)], placement, &mut snap.visual_picks);
            self.append_animation((member.kind + 1, member.reference), entity.step, &mut sprite, layers);
            snap.screen
                .insert(id, json!([id, app.screen_loc, app.name, sprite]));
            snap.screen_order.push(id);
        }
    }

    pub(in crate::bridge) fn pick_at(&self, id: u64, screen_loc: Option<&str>) -> Option<Target> {
        if let Some(target) = self.pick(id) {
            return Some(target);
        }
        let snapshot = self.last.as_ref()?;
        if let Some(pick) = snapshot.visual_picks.entries.get(&id) {
            let [x, y] = match pick.location {
                Some(location) => location,
                None => self.screen_coordinates(snapshot, screen_loc)?,
            };
            return Some(Target { kind: pick.kind, reference: pick.reference, x, y });
        }
        let row = snapshot.screen.get(&id)?;
        let member = self.screen.entries.iter().find(|m| m.browser_id() == id)?;
        if row[3]["m"] == 0 || self.screen_binding(member)?.1.mouse == 0 {
            return None;
        }
        let [x, y] = self.screen_coordinates(snapshot, screen_loc)?;
        Some(Target { kind: member.kind, reference: member.reference, x, y })
    }

    fn screen_coordinates(&self, snapshot: &Snapshot, screen_loc: Option<&str>) -> Option<[u16; 2]> {
        let (col, line) = screen_loc?.split_once(',')?;
        let geo = self.geometry?;
        let world_coord = |axis: usize, part: &str| {
            let (tile, pixel) = part.split_once(':')?;
            let tile = tile.parse::<u16>().ok()?;
            let pixel = pixel.parse::<u8>().ok()?;
            let radius = snapshot.radius[axis];
            if !(1..=2 * radius + 1).contains(&tile) || !(1..=32).contains(&pixel) {
                return None;
            }
            let coord = i32::from(snapshot.camera[axis]) + i32::from(tile) - i32::from(radius);
            (1..=i32::from(geo.world[axis]))
                .contains(&coord)
                .then_some(coord as u16)
        };
        Some([world_coord(0, col)?, world_coord(1, line)?])
    }
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
