use super::*;
use crate::byond_media::{decode_animate, AnimatePacket};

pub(super) struct Animation {
    received: f32,
    packet: AnimatePacket,
}

impl MapView {
    pub(super) fn apply_animation(&mut self, body: &[u8]) -> Result<()> {
        let packet = decode_animate(body).ok_or("unsupported animate frame")?;
        if !matches!(packet.atom_kind, 1..=3 | 13) {
            return Err("unsupported animation target");
        }
        let key = (packet.atom_kind, packet.atom_id);
        let received = self.time_ds();
        if packet.active == 1 && !packet.steps.is_empty() {
            if self.animations.len() >= MAX_ENTITIES && !self.animations.contains_key(&key) {
                return Err("native animation cache limit reached");
            }
            self.animations.insert(key, Animation { received, packet });
        } else {
            self.animations.remove(&key);
        }
        self.dirty = true;
        Ok(())
    }

    pub(super) fn append_animation<'a>(
        &self,
        key: (u8, u32),
        offset: [i16; 2],
        sprite: &mut Value,
        layers: &mut LayerView<'_, impl FnMut(u32) -> Option<&'a str>>,
    ) {
        let Some(animation) = self.animations.get(&key) else {
            return;
        };
        let bytes = animation.packet.steps.len() * 1024;
        if bytes > layers.bytes {
            return;
        }
        layers.bytes -= bytes;
        let mut tracks = Vec::new();
        let mut steps = Vec::new();
        let mut loops = 1;
        let mut mode = "base";
        let mut start = animation.received + animation.packet.elapsed_ds;
        let mut final_values = serde_json::Map::new();
        for (index, step) in animation.packet.steps.iter().enumerate() {
            layers.watched.extend([step.from_app, step.to_app]);
            let (Some(from), Some(to)) =
                (self.apps.get(&step.from_app), self.apps.get(&step.to_app))
            else {
                return;
            };
            if !from.visible_to(self.see_invisible) || !to.visible_to(self.see_invisible) {
                return;
            }
            let parallel = step.flags & 4 != 0;
            let extension_start = step
                .step_ext
                .filter(|&(flags, _)| flags & 0x4000 != 0)
                .map(|(_, time)| time);
            if index == 0 || parallel || extension_start.is_some() && step.chain_target.is_some() {
                if !steps.is_empty() {
                    tracks.push(json!({ "s": start, "l": loops, "st": std::mem::take(&mut steps), "mode": mode }));
                }
                let offset = if index == 0 {
                    animation.packet.elapsed_ds
                } else {
                    0.0
                };
                start =
                    animation.received + step.start_offset_ds.or(extension_start).unwrap_or(offset);
                mode = if index == 0 {
                    "base"
                } else if parallel {
                    "parallel"
                } else {
                    "replace"
                };
                loops = step.loops;
            }
            let values = changes(from, to, offset, &mut layers.icon);
            for (key, _, end) in &values {
                final_values.insert((*key).to_string(), end.clone());
            }
            steps.push(json!({ "t": step.duration_ds.max(0.0), "e": step.easing, "f": step.flags, "v": values }));
        }
        tracks.push(json!({ "s": start, "l": loops, "st": steps, "mode": mode }));
        if let Some(slice) = &animation.packet.slice {
            let original_start =
                animation.received + animation.packet.steps[0].start_offset_ds.unwrap_or(0.0);
            sprite["as"] = json!({ "start": animation.received, "phase": original_start + slice.offset_ds,
                "duration": slice.duration_ds, "loops": slice.loops });
        }
        sprite.as_object_mut().unwrap().extend(final_values);
        sprite["an"] = Value::Array(tracks);
    }
}

fn changes<'a>(
    from: &Appearance,
    to: &Appearance,
    step: [i16; 2],
    icon: &mut impl FnMut(u32) -> Option<&'a str>,
) -> Vec<(&'static str, Value, Value)> {
    let offset = |app: &Appearance, i: usize| {
        i32::from(app.offset[i]) + i32::from(*step.get(i).unwrap_or(&0))
    };
    let color = |app: &Appearance| {
        if let Some(matrix) = &app.matrix {
            json!(matrix)
        } else {
            let [r, g, b, _] = app.rgba;
            json!(format!("#{r:02x}{g:02x}{b:02x}"))
        }
    };
    let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let icons = if from.slot == to.slot {
        (Value::Null, Value::Null)
    } else {
        (
            json!(icon(from.slot).unwrap_or_default()),
            json!(icon(to.slot).unwrap_or_default()),
        )
    };
    [
        ("i", icons.0, icons.1),
        ("s", json!(from.state), json!(to.state)),
        ("d", json!(from.dir), json!(to.dir)),
        ("mt", json!(from.maptext), json!(to.maptext)),
        ("mw", json!(from.maptext_size[0]), json!(to.maptext_size[0])),
        ("mh", json!(from.maptext_size[1]), json!(to.maptext_size[1])),
        ("mx", json!(from.maptext_pos[0]), json!(to.maptext_pos[0])),
        ("my", json!(from.maptext_pos[1]), json!(to.maptext_pos[1])),
        ("x", json!(offset(from, 0)), json!(offset(to, 0))),
        ("y", json!(offset(from, 1)), json!(offset(to, 1))),
        ("w", json!(offset(from, 2)), json!(offset(to, 2))),
        ("z", json!(offset(from, 3)), json!(offset(to, 3))),
        ("a", json!(from.rgba[3]), json!(to.rgba[3])),
        ("c", color(from), color(to)),
        ("l", json!(from.layer), json!(to.layer)),
        (
            "tr",
            json!(from.transform.unwrap_or(identity)),
            json!(to.transform.unwrap_or(identity)),
        ),
    ]
    .into_iter()
    .filter(|(_, from, to)| from != to)
    .collect()
}
