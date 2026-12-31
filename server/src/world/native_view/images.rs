//! Per-connection private image handles. 516.1689 turf-reticle captures use
//! 51 to add, 53 to refresh and 52 to remove the same handle.
use super::*;
use crate::fast::HashSet;

#[derive(Clone, Copy)]
pub(super) struct Image {
    pub id: ObjId,
    pub host_kind: u8,
    pub host: u32,
    pub image_override: bool,
    pub invisibility: u8,
    pub explicit_dir: bool,
}

#[derive(Default)]
pub(super) struct ImagesCache {
    initialized: bool,
    list_ptr: usize,
    list_valid: Option<Rc<std::cell::Cell<bool>>>,
    world_dims: (i32, i32),
    obj_del_epoch: u64,
    mirror_epoch: u32,
    mirror_sweep_rev: u64,
    mirror_stale_rev: u64,
    mirror_pass: u32,
    pub(super) images: Vec<Image>,
    pub(super) omitted: u32,
    image_ids: HashSet<ObjId>,
    pub(super) bindings_valid: bool,
    pub(super) bindings_wire_rev: u64,
    pub(super) all_settled: bool,
}

impl ImagesCache {
    /// Returns `true` when `self.images` and `self.omitted` are unchanged since the previous tick.
    pub(super) fn refresh(&mut self, vm: &mut Vm, client: ObjId, mirror: &mut mirror::Mirror) -> bool {
        let list_opt = match vm.obj(client).and_then(|o| o.vars.get_sym(sym::IMAGES)) {
            Some(Value::List(list)) => Some(list.clone()),
            _ => None,
        };
        let empty_now = list_opt.as_ref().is_none_or(|l| l.borrow().items.is_empty());
        if empty_now {
            if self.initialized && self.images.is_empty() && self.omitted == 0 {
                self.mirror_epoch = mirror.epoch;
                self.mirror_sweep_rev = mirror.sweep_rev;
                self.mirror_stale_rev = mirror.stale_rev;
                self.mirror_pass = mirror.pass();
                return true;
            }
            *self = Self {
                initialized: true,
                world_dims: (vm.maxx, vm.maxy),
                obj_del_epoch: vm.obj_del_epoch,
                mirror_epoch: mirror.epoch,
                mirror_sweep_rev: mirror.sweep_rev,
                mirror_stale_rev: mirror.stale_rev,
                mirror_pass: mirror.pass(),
                all_settled: true,
                ..Self::default()
            };
            return false;
        }
        let list = list_opt.unwrap();
        let list_ptr = Rc::as_ptr(&list) as usize;
        let mirror_clean = self.mirror_stale_rev == mirror.stale_rev
            || (self.mirror_pass.wrapping_add(1) == mirror.pass()
                && mirror.global_invalidation_pass <= self.mirror_pass
                && !mirror.pass_dirty_ids.iter().any(|id| self.image_ids.contains(id)));
        if self.initialized
            && self.omitted == 0
            && self.list_ptr == list_ptr
            && self.list_valid.as_ref().is_some_and(|v| v.get())
            && self.world_dims == (vm.maxx, vm.maxy)
            && self.obj_del_epoch == vm.obj_del_epoch
            && self.mirror_epoch == mirror.epoch
            && self.mirror_sweep_rev == mirror.sweep_rev
            && mirror_clean
        {
            self.mirror_stale_rev = mirror.stale_rev;
            self.mirror_pass = mirror.pass();
            return true;
        }

        let (images, omitted) = collect(vm, client, mirror);
        let mut image_ids = HashSet::with_capacity_and_hasher(images.len(), Default::default());
        for img in &images {
            image_ids.insert(img.id);
        }
        let list_valid = if omitted == 0 {
            let valid = Rc::new(std::cell::Cell::new(true));
            if let Ok(mut list_mut) = list.try_borrow_mut() {
                list_mut.watch_items(&valid);
                Some(valid)
            } else {
                None
            }
        } else {
            None
        };
        self.initialized = true;
        self.list_ptr = list_ptr;
        self.list_valid = list_valid;
        self.world_dims = (vm.maxx, vm.maxy);
        self.obj_del_epoch = vm.obj_del_epoch;
        self.mirror_epoch = mirror.epoch;
        self.mirror_sweep_rev = mirror.sweep_rev;
        self.mirror_stale_rev = mirror.stale_rev;
        self.mirror_pass = mirror.pass();
        self.images = images;
        self.omitted = omitted;
        self.image_ids = image_ids;
        self.bindings_valid = false;
        self.all_settled = false;
        false
    }
}

pub(super) fn collect(vm: &mut Vm, client: ObjId, mirror: &mut mirror::Mirror) -> (Vec<Image>, u32) {
    let Some(Value::List(list)) = vm.obj(client).and_then(|o| o.vars.get_sym(sym::IMAGES)) else {
        return (Vec::new(), 0);
    };
    let list = list.clone();
    let list = list.borrow();
    if list.items.is_empty() {
        return (Vec::new(), 0);
    }
    let mut seen = HashSet::default();
    let mut images = Vec::new();
    let mut omitted = 0;
    for id in list.items.iter().filter_map(Value::as_ref) {
        let Some(image) = vm.obj(id) else { continue };
        if !vm.has_type_flag(image.ty, tflags::IMAGE) {
            continue;
        }
        let loc = image.vars.get_sym(sym::LOC).and_then(Value::as_ref);
        let (host_kind, host_id) = match loc.and_then(|id| vm.obj(id).map(|o| (id, o))) {
            Some((_, o)) if o.kind == Kind::Turf => {
                let Some(cell) = visual::turf_reference(vm, o.xyz) else {
                    omitted |= OMIT_IMAGES;
                    continue;
                };
                (7, cell)
            }
            Some((id, o)) if o.kind == Kind::Mob => (2, id.0),
            Some((id, o)) if o.kind.is_movable() => (1, id.0),
            Some((id, o)) if o.kind == Kind::Area => (4, id.0),
            None => (0, 0xffff),
            _ => {
                omitted |= OMIT_IMAGES;
                continue;
            }
        };
        if !seen.insert(id) {
            continue;
        }
        let image_override = image.vars.get_sym(sym::OVERRIDE).is_some_and(Value::truthy);
        let explicit_dir = vm.appearance_has_explicit_dir(id);
        let invisibility = native_visibility(vm, id, sym::INVISIBILITY);
        if mirror.record(vm, id).is_none() { continue; }
        images.push(Image {
            id,
            host_kind,
            host: host_id,
            invisibility,
            image_override,
            explicit_dir,
        });
    }
    (images, omitted)
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Binding {
    pub members: Vec<visual::Member>,
    pub appearance: u32,
    pub host_kind: u8,
    pub host: u32,
}

impl Binding {
    fn body(&self, handle: u32) -> Vec<u8> {
        let mut body = handle.to_le_bytes().to_vec();
        push_u32(&mut body, self.appearance);
        body.push(self.host_kind);
        push_u32(&mut body, self.host);
        visual::write_members(&mut body, &self.members);
        body
    }
}

#[derive(Default)]
pub(super) struct Membership {
    bound: HashMap<ObjId, (u32, Binding)>,
    free: Vec<u32>,
    next: u32,
}

impl Membership {
    pub(super) fn ids(&self) -> impl Iterator<Item = ObjId> + '_ { self.bound.keys().copied() }

    pub(super) fn handle(&self, id: ObjId) -> Option<u32> { self.bound.get(&id).map(|v| v.0) }

    pub(super) fn mark_wire_used(&self, wire: &mut wire_ids::WireIds) {
        for (_, binding) in self.bound.values() {
            if matches!(binding.host_kind, 1 | 2) {
                wire.mark_used(binding.host);
            }
            for &(kind, reference) in &binding.members {
                if matches!(kind, 2 | 3) {
                    wire.mark_used(reference);
                }
            }
        }
    }

    pub(super) fn update(&mut self, images: &[(ObjId, Binding)], frames: &mut Vec<(u16, Vec<u8>)>) {
        if self.bound.is_empty() && images.is_empty() { return; }
        if self.bound.len() == images.len()
            && images
                .iter()
                .all(|(id, binding)| self.bound.get(id).is_some_and(|(_, old)| old == binding))
        {
            return;
        }
        let keep: HashSet<_> = images.iter().map(|(id, _)| *id).collect();
        self.bound.retain(|id, (handle, _)| {
            if keep.contains(id) { return true; }
            frames.push((52, handle.to_le_bytes().to_vec()));
            self.free.push(*handle);
            false
        });
        for (id, binding) in images {
            if let Some((handle, old)) = self.bound.get_mut(id) {
                if old != binding {
                    frames.push((53, binding.body(*handle)));
                    *old = binding.clone();
                }
            } else {
                let handle = self.free.pop().unwrap_or_else(|| {
                    let handle = self.next;
                    self.next += 1;
                    handle
                });
                self.bound.insert(*id, (handle, binding.clone()));
                frames.push((51, binding.body(handle)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_turf_reticle_lifecycle() {
        let id = ObjId(900);
        let left = Binding { members: vec![], appearance: 8, host_kind: 7, host: 38 };
        let right = Binding { members: vec![], appearance: 8, host_kind: 7, host: 42 };
        let mut owner = Membership::default();
        let mut frames = Vec::new();
        owner.update(&[(id, left.clone())], &mut frames);
        owner.update(&[(id, left.clone())], &mut frames);
        owner.update(&[(id, right.clone())], &mut frames);
        owner.update(&[], &mut frames);
        owner.update(&[(id, right.clone())], &mut frames);
        let left_record = vec![0,0,0,0, 8,0,0,0, 7, 38,0,0,0, 0,0];
        let right_record = vec![0,0,0,0, 8,0,0,0, 7, 42,0,0,0, 0,0];
        assert_eq!(frames, vec![(51,left_record), (53,right_record.clone()),
                                (52,vec![0;4]), (51,right_record.clone())]);
        let mut next_session = Membership::default();
        frames.clear();
        next_session.update(&[], &mut frames);
        assert!(frames.is_empty());
        next_session.update(&[(id, right.clone())], &mut frames);
        assert_eq!(frames, vec![(51,right_record)]);
    }

    #[test]
    fn reuse_a_revoked_handle_after_removal_and_retain_other_bindings() {
        let mut owner = Membership::default();
        let mut frames = Vec::new();
        let a = Binding { members: vec![], appearance: 3, host_kind: 7, host: 0 };
        let b = Binding { members: vec![], appearance: 9, host_kind: 7, host: 0 };
        owner.update(&[(ObjId(80000), a.clone()), (ObjId(90000), a.clone())], &mut frames);
        assert_eq!(frames, [(51,a.body(0)),(51,a.body(1))]);
        frames.clear();
        owner.update(&[(ObjId(90000), b.clone()), (ObjId(100000), a.clone())], &mut frames);
        assert_eq!(frames, [(52,vec![0;4]),(53,b.body(1)),(51,a.body(0))]);
    }

    #[test]
    fn capture_c_images_and_icon_size_match_stock_bytes() {
        fn unhex(s: &str) -> Vec<u8> {
            (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
        }
        // C[08]: turf_ovr (dir=SOUTH explicit, override=1, plane=FLOAT_PLANE, layer=-1, icon_size=48)
        let mut turf_ovr = super::parse_appearance_with_defaults(
            r#"{"i":"garments.dmi","s":"jacket","d":2,"l":-1,"p":-32767}"#,
            true,
            (48, 48),
        );
        turf_ovr.image_override = true;
        turf_ovr.explicit_layer_dir = true;
        let mut c08 = super::encode_appearance("", Some(1), 4, &turf_ovr, &[], &Default::default());
        c08[..4].copy_from_slice(&9u32.to_le_bytes());
        assert_eq!(
            c08,
            unhex("090000000000010000006a61636b657400000030003000000000000204020600000001ffff0000000000000000000080bf00800200000180"),
        );

        // C[10]: obj_add (override=0, no explicit dir)
        let mut obj_add = super::parse_appearance_with_defaults(
            r#"{"i":"garments.dmi","s":"badge","d":2,"l":-1,"p":-32767}"#,
            true,
            (48, 48),
        );
        obj_add.explicit_layer_dir = false;
        let mut c10 = super::encode_appearance("", Some(1), 4, &obj_add, &[], &Default::default());
        c10[..4].copy_from_slice(&8u32.to_le_bytes());
        assert_eq!(
            c10,
            unhex("08000000000001000000626164676500000030003000000000000204000000000001ffff0000000000000000000080bf00800200000180"),
        );

        // C[12]: obj_ovr (override=1, no explicit dir)
        let mut obj_ovr = super::parse_appearance_with_defaults(
            r#"{"i":"garments.dmi","s":"pack","d":2,"l":-1,"p":-32767}"#,
            true,
            (48, 48),
        );
        obj_ovr.explicit_layer_dir = false;
        obj_ovr.image_override = true;
        let mut c12 = super::encode_appearance("", Some(1), 4, &obj_ovr, &[], &Default::default());
        c12[..4].copy_from_slice(&11u32.to_le_bytes());
        assert_eq!(
            c12,
            unhex("0b0000000000010000007061636b00000030003000000000000204000400000001ffff0000000000000000000080bf00800200000180"),
        );

        // C[09], C[11], C[13], C[15], C[17], C[41]: host_kind 7 (turf), 1 (obj), 2 (mob)
        assert_eq!(Binding { members: vec![], appearance: 9, host_kind: 7, host: 0x6f }.body(0), unhex("0000000009000000076f0000000000"));
        assert_eq!(Binding { members: vec![], appearance: 8, host_kind: 1, host: 0 }.body(1), unhex("010000000800000001000000000000"));
        assert_eq!(Binding { members: vec![], appearance: 11, host_kind: 1, host: 1 }.body(2), unhex("020000000b00000001010000000000"));
        assert_eq!(Binding { members: vec![], appearance: 10, host_kind: 2, host: 1 }.body(3), unhex("030000000a00000002010000000000"));
        assert_eq!(Binding { members: vec![], appearance: 12, host_kind: 2, host: 0 }.body(4), unhex("040000000c00000002000000000000"));
        assert_eq!(Binding { members: vec![], appearance: 13, host_kind: 2, host: 0 }.body(5), unhex("050000000d00000002000000000000"));
    }
}
