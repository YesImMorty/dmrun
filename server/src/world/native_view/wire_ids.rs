// DreamSeeker sizes its object tables by the largest id it has seen and rescans them after
// every movable frame, so objects and mobs go on the wire as small per-connection numbers.
// A reused number gets a new serial, otherwise DreamSeeker takes the new object for the old one.
use super::*;
use std::collections::VecDeque;

/// Delay reuse of freed wire IDs across this many subsequent view updates so
/// in-flight DreamSeeker clicks and 1 Hz Stat() rows cannot hit an ABA target.
pub(super) const COOLDOWN_VIEWS: u64 = 15;

/// Cap emergency recycling so burst churn cannot inflate DreamSeeker's dense
/// object table while IDs are waiting in cooldown.
const EMERGENCY_RECYCLE_LIMIT: usize = 8192;

#[derive(Default)]
pub(super) struct WireIds {
    by_obj: HashMap<ObjId, u32>,
    objs: Vec<Option<ObjId>>,
    used: Vec<bool>,
    serials: Vec<u16>,
    free: VecDeque<u32>,
    cooldown: VecDeque<(u64, u32)>,
    pins: HashMap<u32, u32>,
    view_seq: u64,
}

impl WireIds {
    pub(super) fn wire(&mut self, id: ObjId) -> u32 {
        let wire = match self.by_obj.get(&id) {
            Some(&wire) => wire,
            None => {
                let wire = self.fresh();
                self.by_obj.insert(id, wire);
                self.objs[wire as usize] = Some(id);
                wire
            }
        };
        self.used[wire as usize] = true;
        wire
    }

    /// The number an answer names `id` by. It goes to nothing else until `unpin`.
    pub(super) fn pin(&mut self, id: ObjId) -> u32 {
        let wire = self.get(id).unwrap_or_else(|| self.fresh());
        *self.pins.entry(wire).or_default() += 1;
        wire
    }

    pub(super) fn unpin(&mut self, wire: u32) {
        let Some(pins) = self.pins.get_mut(&wire) else { return };
        *pins -= 1;
        if *pins == 0 {
            self.pins.remove(&wire);
            if self.obj(wire).is_none() {
                self.cooldown.push_back((self.view_seq, wire));
            }
        }
    }

    pub(super) fn forget_use(&mut self) {
        self.used.fill(false);
    }

    pub(super) fn get(&self, id: ObjId) -> Option<u32> {
        self.by_obj.get(&id).copied()
    }

    pub(super) fn obj(&self, wire: u32) -> Option<ObjId> {
        self.objs.get(wire as usize).copied().flatten()
    }

    pub(super) fn serial(&self, wire: u32) -> u16 {
        self.serials.get(wire as usize).copied().unwrap_or(1)
    }

    /// An id untouched by a whole view update has already had its removal sent, so it
    /// enters cooldown and is only handed out again after `COOLDOWN_VIEWS` later view
    /// updates (unless emergency recycling caps table growth).
    /// With `release` only what was touched since `forget_use` stays.
    pub(super) fn finish_view(&mut self, release: bool) {
        self.view_seq = self.view_seq.saturating_add(1);
        let seq = self.view_seq;
        while let Some(&(freed_at, wire)) = self.cooldown.front() {
            if seq >= freed_at.saturating_add(COOLDOWN_VIEWS) {
                self.cooldown.pop_front();
                self.free.push_back(wire);
            } else {
                break;
            }
        }
        if !release { return; }
        for (wire, used) in self.used.iter_mut().enumerate() {
            if !std::mem::take(used) {
                if let Some(id) = self.objs[wire].take() {
                    self.by_obj.remove(&id);
                    if !self.pins.contains_key(&(wire as u32)) {
                        self.cooldown.push_back((seq, wire as u32));
                    }
                }
            }
        }
    }

    fn fresh(&mut self) -> u32 {
        let recycled = self.free.pop_front().or_else(|| {
            (self.objs.len() > EMERGENCY_RECYCLE_LIMIT)
                .then(|| self.cooldown.pop_front().map(|(_, wire)| wire))
                .flatten()
        });
        match recycled {
            Some(wire) => {
                let serial = &mut self.serials[wire as usize];
                *serial = if *serial >= 0xfffe { 1 } else { *serial + 1 };
                wire
            }
            None => self.grow(),
        }
    }

    fn grow(&mut self) -> u32 {
        // Zero stays unused like ObjId(0), and 0xffff is the client's "none" link.
        while self.objs.is_empty() || self.objs.len() == 0xffff {
            self.objs.push(None);
            self.used.push(false);
            self.serials.push(1);
        }
        self.objs.push(None);
        self.used.push(false);
        self.serials.push(1);
        (self.objs.len() - 1) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_object_ids_become_small_and_stable() {
        let mut ids = WireIds::default();
        let a = ids.wire(ObjId(2_483_019));
        let b = ids.wire(ObjId(1_735_493));
        assert_eq!((a, b), (1, 2));
        assert_eq!(ids.wire(ObjId(2_483_019)), 1);
        assert_eq!(ids.obj(2), Some(ObjId(1_735_493)));
        assert_eq!(ids.obj(0), None);
    }

    #[test]
    fn released_ids_wait_through_cooldown_before_fifo_reuse() {
        let mut ids = WireIds::default();
        let kept = ids.wire(ObjId(500_000));
        let gone_first = ids.wire(ObjId(600_000));
        let gone_second = ids.wire(ObjId(600_001));
        ids.finish_view(true);

        // Removal tick still names gone_first so its removal packet uses its old wire ID.
        ids.wire(ObjId(500_000));
        ids.wire(ObjId(600_000));
        ids.wire(ObjId(600_001));
        ids.finish_view(true);

        // Update that never names gone_first releases it into cooldown; gone_second leaves one view later.
        ids.wire(ObjId(500_000));
        ids.wire(ObjId(600_001));
        assert_eq!(ids.wire(ObjId(700_000)), 4);
        ids.finish_view(true);
        assert_eq!(ids.get(ObjId(600_000)), None);
        assert_eq!(ids.obj(gone_first), None);

        // Immediately on the next update (during cooldown), a fresh object must not ABA-reuse gone_first.
        ids.wire(ObjId(500_000));
        ids.wire(ObjId(700_000));
        let during_cooldown = ids.wire(ObjId(800_000));
        assert_ne!(during_cooldown, gone_first);
        assert_eq!(ids.obj(gone_first), None);
        ids.finish_view(true);
        // Now gone_second was released one view after gone_first.
        assert_eq!(ids.obj(gone_second), None);

        // Advance through the remaining cooldown views for gone_first (COOLDOWN_VIEWS - 1 more updates).
        for step in 1..COOLDOWN_VIEWS {
            ids.wire(ObjId(500_000));
            ids.wire(ObjId(700_000));
            ids.wire(ObjId(800_000));
            if step == COOLDOWN_VIEWS - 1 {
                // Still inside cooldown before finish_view() reaches freed_at + COOLDOWN_VIEWS.
                let still_fresh = ids.wire(ObjId(800_001));
                assert_ne!(still_fresh, gone_first);
            }
            ids.finish_view(true);
        }

        // After COOLDOWN_VIEWS updates, gone_first is recycled first (FIFO) with a bumped serial,
        // while gone_second needs one more update before becoming eligible.
        assert_eq!(ids.wire(ObjId(900_000)), gone_first);
        assert_eq!(ids.wire(ObjId(500_000)), kept);
        assert_eq!((ids.serial(kept), ids.serial(gone_first)), (1, 2));
        assert_ne!(ids.wire(ObjId(900_001)), gone_second);
        ids.finish_view(true);

        // One view later, gone_second matures out of cooldown too.
        assert_eq!(ids.wire(ObjId(900_002)), gone_second);
        assert_eq!(ids.serial(gone_second), 2);
    }

    #[test]
    fn repeated_churn_stays_compact_and_emergency_recycle_caps_growth() {
        let mut ids = WireIds::default();
        let mut next_obj = 200_000u32;

        // Steady churn across 60 views stays well below the emergency cap.
        let mut max_steady_wire = 0u32;
        for _ in 0..60 {
            for _ in 0..20 {
                let wire = ids.wire(ObjId(next_obj));
                next_obj += 1;
                max_steady_wire = max_steady_wire.max(wire);
            }
            ids.finish_view(true);
        }
        assert!(
            max_steady_wire <= 20 * (COOLDOWN_VIEWS as u32 + 2),
            "expected bounded reuse over churn, got max wire {max_steady_wire}"
        );

        // Extreme burst churn within cooldown triggers emergency recycling so wire IDs
        // never grow past EMERGENCY_RECYCLE_LIMIT while fewer objects are simultaneously live.
        let mut burst = WireIds::default();
        let mut max_burst_wire = 0u32;
        for _ in 0..10 {
            for _ in 0..2000 {
                let wire = burst.wire(ObjId(next_obj));
                next_obj += 1;
                max_burst_wire = max_burst_wire.max(wire);
            }
            burst.finish_view(true);
        }
        assert!(
            max_burst_wire <= EMERGENCY_RECYCLE_LIMIT as u32,
            "expected emergency recycle to cap wire IDs at {EMERGENCY_RECYCLE_LIMIT}, got {max_burst_wire}"
        );
    }

    #[test]
    fn skips_the_client_none_link() {
        let mut ids = WireIds::default();
        let last = (1..=0xffffu32).map(|n| ids.wire(ObjId(1_000_000 + n))).last().unwrap();
        assert_eq!(last, 0x10000);
        assert_eq!(ids.obj(0xffff), None);
    }
}
