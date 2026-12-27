use super::*;
use crate::byond_media::{encode_animate, AnimatePacket, AnimateStep};
use crate::natives::{AnimChain, AnimTrack, FilterKey};

type Target = (u8, u32);
pub(super) type Sent = HashMap<Target, (ObjId, u64, u16)>;

/// One animation of an atom or of one of its filters.
#[derive(Clone, Copy)]
pub(super) struct Chain<'a> {
    id: u16,
    track: &'a AnimTrack,
    filter: Option<&'a FilterKey>,
    tag: Option<&'a str>,
    replaces: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Chains<'a> {
    Combined(&'a [AnimChain]),
    Plain(&'a [AnimTrack]),
}

impl<'a> Chains<'a> {
    pub(super) fn len(self) -> usize {
        match self {
            Self::Combined(list) => list.len(),
            Self::Plain(tracks) => tracks.len(),
        }
    }

    pub(super) fn iter(self) -> impl Iterator<Item = Chain<'a>> {
        let (combined, plain) = match self {
            Self::Combined(list) => (list, &[][..]),
            Self::Plain(tracks) => (&[][..], tracks),
        };
        combined
            .iter()
            .map(|c| Chain {
                id: c.id,
                track: &c.track,
                filter: c.filter.as_ref(),
                tag: c.tag.as_deref(),
                replaces: !c.track.parallel,
            })
            .chain(plain.iter().enumerate().map(|(at, track)| Chain {
                id: (at as u16).wrapping_add(1).max(1),
                track,
                filter: None,
                tag: None,
                replaces: false,
            }))
    }
}

pub(super) fn chains(vm: &Vm, id: ObjId) -> Option<Chains<'_>> {
    if let Some(list) = vm.ext.chains.get(&id) {
        return Some(Chains::Combined(list));
    }
    vm.ext.animations.get(&id).map(|tracks| Chains::Plain(tracks))
}

pub(super) fn fingerprint(chains: Chains<'_>) -> u64 {
    let mut h = foldhash::fast::FixedState::default().build_hasher();
    chains.len().hash(&mut h);
    for chain in chains.iter() {
        let t = chain.track;
        (chain.id, t.start.to_bits(), t.loops, t.steps.len()).hash(&mut h);
        for s in &t.steps {
            (s.time.to_bits(), s.easing, s.vars.len()).hash(&mut h);
            for (k, from_v, to_v) in &s.vars {
                k.hash(&mut h);
                from_v.to_string().hash(&mut h);
                to_v.to_string().hash(&mut h);
            }
        }
    }
    h.finish()
}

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
        chains: Chains<'_>,
        app: &NativeAppearance,
        name: &str,
        flags: u8,
        verbs: &[u16],
    ) {
        let active: smallvec::SmallVec<[Chain<'_>; 4]> = chains
            .iter()
            .filter(|c| !c.track.steps.is_empty() && c.track.running(self.now))
            .filter(|c| c.filter.is_none_or(|key| app.filters.iter().any(|f| f.is(key))))
            .collect();
        let Some(first) = active.first() else { return };
        if active.iter().map(|c| c.track.steps.len()).sum::<usize>() > u16::MAX as usize {
            encoder.unsupported |= OMIT_ANIMATIONS;
            return;
        }
        // Intern even for unchanged tracks. Step appearances must stay pinned
        // until DreamSeeker finishes using them, including on unrelated updates.
        let mut steps = Vec::new();
        let mut fingerprint = foldhash::fast::FixedState::default().build_hasher();
        for (ti, chain) in active.iter().enumerate() {
            let track = chain.track;
            let patch = |app: &mut NativeAppearance, key: &str, value: &serde_json::Value| match chain.filter {
                Some(filter) => app.filters.iter_mut().filter(|f| f.is(filter)).for_each(|f| patch_filter_var(f, key, value)),
                None => patch_native_app_var(app, key, value),
            };
            chain.id.hash(&mut fingerprint);
            track.start.to_bits().hash(&mut fingerprint);
            track.loops.hash(&mut fingerprint);
            // DM already exposes the final values. Walk the sequence backwards
            // to restore the actual endpoints of steps that edit different vars.
            let mut after = app.clone();
            let mut endpoints = Vec::with_capacity(track.steps.len());
            for step in track.steps.iter().rev() {
                for (key, _, to) in &step.vars {
                    patch(&mut after, key, to);
                }
                let to = encoder.appearance(&after, name, flags, verbs);
                for (key, from, _) in &step.vars {
                    patch(&mut after, key, from);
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
                let replaces = head && ti > 0 && chain.replaces;
                let parallel = head && ti > 0 && !chain.replaces;
                (head, from_app, to_app, s.time.to_bits(), s.easing).hash(&mut fingerprint);
                steps.push(AnimateStep {
                    from_app,
                    to_app,
                    duration_ds: s.time,
                    loops: if head { track.loops } else { 1 },
                    easing: s.easing as u8,
                    flags: if parallel { 4 } else if replaces { 0x80 } else { 0 },
                    step_ext: replaces.then_some((0x4000, track.start - self.now)),
                    start_offset_ds: parallel.then_some(track.start - self.now),
                    chain_tag: if head { chain.id } else { 0 },
                    chain_target: head.then(|| filter_name_id(chain.tag.unwrap_or_default())),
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
                elapsed_ds: first.track.start - self.now,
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
