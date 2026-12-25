use super::*;
use crate::byond_media::{encode_animate, AnimatePacket, AnimateStep};
use crate::natives::AnimTrack;

type Target = (u8, u32);
pub(super) type Sent = HashMap<Target, (ObjId, u64, u16)>;

pub(super) struct Updates<'a> {
    pub previous: &'a Sent,
    pub current: Sent,
    pub bodies: Vec<Vec<u8>>,
    pub now: f32,
}

impl Updates<'_> {
    pub(super) fn track(
        &mut self,
        encoder: &mut LayerEncoder<'_>,
        id: ObjId,
        target: Target,
        serial: u16,
        tracks: &[AnimTrack],
        app: &NativeAppearance,
        name: &str,
        flags: u8,
        verbs: &[u16],
    ) {
        let active: Vec<_> = tracks
            .iter()
            .filter(|t| {
                !t.steps.is_empty()
                    && (t.loops <= 0 || t.start + t.duration() * t.loops as f32 > self.now)
            })
            .collect();
        let Some(first) = active.first() else { return };
        if active.iter().map(|t| t.steps.len()).sum::<usize>() > u16::MAX as usize {
            encoder.unsupported |= OMIT_ANIMATIONS;
            return;
        }
        // Intern even for unchanged tracks. Step appearances must stay pinned
        // until DreamSeeker finishes using them, including on unrelated updates.
        let mut steps = Vec::new();
        let mut fingerprint = foldhash::fast::FixedState::default().build_hasher();
        for (ti, track) in active.iter().enumerate() {
            track.start.to_bits().hash(&mut fingerprint);
            track.loops.hash(&mut fingerprint);
            // DM already exposes the final values. Walk the sequence backwards
            // to restore the actual endpoints of steps that edit different vars.
            let mut after = app.clone();
            let mut endpoints = Vec::with_capacity(track.steps.len());
            for step in track.steps.iter().rev() {
                for (key, _, to) in &step.vars {
                    patch_native_app_var(&mut after, key, to);
                }
                let to = encoder.appearance(&after, name, flags, verbs);
                for (key, from, _) in &step.vars {
                    patch_native_app_var(&mut after, key, from);
                }
                let from = encoder.appearance(&after, name, flags, verbs);
                endpoints.push((from, to));
            }
            for (si, (s, (from_app, to_app))) in track
                .steps
                .iter()
                .zip(endpoints.into_iter().rev())
                .enumerate()
            {
                let head = si == 0;
                let parallel = head && ti > 0;
                (head, from_app, to_app, s.time.to_bits(), s.easing).hash(&mut fingerprint);
                steps.push(AnimateStep {
                    from_app,
                    to_app,
                    duration_ds: s.time,
                    loops: if head { track.loops } else { 1 },
                    easing: s.easing as u8,
                    flags: if parallel { 4 } else { 0 },
                    step_ext: None,
                    start_offset_ds: parallel.then_some(track.start - self.now),
                    chain_tag: if head { (ti + 1) as u16 } else { 0 },
                    chain_target: head.then_some(0),
                });
            }
        }
        let state = (id, fingerprint.finish(), serial);
        self.current.insert(target, state);
        if self.previous.get(&target) != Some(&state) {
            self.bodies.push(encode_animate(&AnimatePacket {
                atom_kind: target.0,
                atom_id: target.1,
                serial,
                elapsed_ds: first.start - self.now,
                active: 1,
                steps,
                slice: None,
            }));
        }
    }

    /// DreamSeeker creates an empty object for an unknown id, so only targets it still has are cleared.
    pub(super) fn finish(&mut self, known: impl Fn(ObjId, Target) -> bool) {
        for (&(atom_kind, atom_id), &(id, _, serial)) in self.previous {
            let target = (atom_kind, atom_id);
            if !self.current.contains_key(&target) && known(id, target) {
                self.bodies.push(encode_animate(&AnimatePacket {
                    atom_kind,
                    atom_id,
                    serial,
                    elapsed_ds: 0.,
                    active: 1,
                    steps: Vec::new(),
                    slice: None,
                }));
            }
        }
    }
}
