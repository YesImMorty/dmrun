use super::state::{AnimChain, AnimStep, AnimTrack, FilterKey, Timeline};
use crate::interp::*;
use crate::value::ObjId;

type Vars = [(&'static str, serde_json::Value, serde_json::Value)];

const END_NOW: i32 = 1;
const PARALLEL: i32 = 4;
const CONTINUE: i32 = 512;

/// The arguments of an animate() that names an object or starts a parallel sequence.
pub(super) struct Sequence {
    pub loops: i32,
    pub flags: i32,
    pub delay: f32,
    pub tag: Option<String>,
}

impl Vm {
    /// Replays one animate() call on the list DreamDaemon keeps for the atom.
    pub(super) fn extend_chains(&mut self, atom: ObjId, filter: Option<FilterKey>, step: AnimStep, sequence: Option<Sequence>) {
        let now = self.time;
        let (animations, last_chain) = (&self.ext.animations, &mut self.ext.last_chain);
        let mut next_id = || {
            *last_chain = last_chain.checked_add(1).unwrap_or(1);
            *last_chain
        };
        let chains = self.ext.chains.entry(atom).or_insert_with(|| {
            animations.get(&atom).into_iter().flatten()
                .map(|track| AnimChain { id: next_id(), filter: None, tag: None, superseded: false, track: track.clone() })
                .collect::<Vec<_>>()
                .into()
        });
        let Some(Sequence { loops, flags, delay, tag }) = sequence else {
            if let Some(last) = chains.iter_mut().rev().find(|c| filter_matches(&c.filter, &filter)) {
                last.track.steps.push(step);
            }
            return;
        };
        if step.vars.is_empty() && step.time <= 0.0 {
            if tag.is_some() {
                chains.retain(|c| c.tag != tag);
            } else if flags & (PARALLEL | CONTINUE) == 0 {
                chains.clear();
            } else {
                chains.retain(|c| c.track.running(now));
            }
            return;
        }
        end_superseded(chains, now);
        let parallel = flags & PARALLEL != 0 || tag.is_some();
        if flags & CONTINUE != 0 && !parallel {
            if let Some(last) = chains.iter_mut().rev().find(|c| filter_matches(&c.filter, &filter)) {
                last.track.steps.push(step);
                return;
            }
        }
        if flags & END_NOW != 0 && !parallel { chains.clear(); }
        for chain in chains.iter_mut() {
            chain.superseded |= !parallel || tag.is_some() && chain.tag == tag;
        }
        let start = if flags & CONTINUE != 0 {
            let same = chains.iter().filter(|c| filter_matches(&c.filter, &filter)).map(|c| &c.track);
            continued_start(same, &step.vars, now)
        } else {
            now
        };
        let track = AnimTrack { parallel, start: start + delay, loops: if loops == 0 { 1 } else { loops }, steps: vec![step] };
        chains.push(AnimChain { id: next_id(), filter, tag, superseded: false, track });
    }
}

fn filter_matches(a: &Option<FilterKey>, b: &Option<FilterKey>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.matches(b),
        _ => false,
    }
}

/// Forgets finished chains. The loops they had replaced must not run on without them.
pub(crate) fn sweep_chains(chains: &mut Timeline<AnimChain>, now: f32) {
    if chains.iter().all(|c| c.track.running(now)) { return; }
    chains.retain(|c| c.track.running(now));
    end_superseded(chains, now);
}

fn end_superseded(chains: &mut Vec<AnimChain>, now: f32) {
    for chain in chains.iter_mut().filter(|c| c.superseded) { chain.track.loops = 1; }
    chains.retain(|c| c.track.running(now));
}

/// Where ANIMATION_CONTINUE picks up: after the last finite track that shares a var, if any.
pub(super) fn continued_start<'a>(tracks: impl Iterator<Item = &'a AnimTrack>, vars: &Vars, now: f32) -> f32 {
    tracks
        .filter(|t| t.loops > 0)
        .filter(|t| vars.is_empty() || t.steps.iter().any(|s| s.vars.iter().any(|(k, _, _)| vars.iter().any(|(vk, _, _)| vk == k))))
        .map(|t| t.start + t.duration() * t.loops as f32)
        .fold(now, f32::max)
}
