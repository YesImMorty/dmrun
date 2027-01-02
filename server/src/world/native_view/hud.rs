//! DreamDaemon 516 screen-object appearances and nullspace movable bindings.

use super::*;

/// The members of `client.screen` in their order, each once.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn collect(vm: &mut Vm, client: ObjId, mirror: &mut mirror::Mirror, extras: &mut HashMap<ObjId, known::Extra>) -> (Vec<ObjId>, u32) {
    let (entries, omitted, _) = collect_entries(vm, client, mirror);
    let mut members = Vec::with_capacity(entries.len());
    for (id, screen_loc, _) in entries {
        extras.insert(id, known::Extra { screen_loc: Some(screen_loc), at: (0, 0, 0) });
        members.push(id);
    }
    (members, omitted)
}

/// What `client.screen` held when it was last gone over.
#[derive(Default)]
pub(super) struct ScreenCache {
    pub entries: Vec<Entry>,
    pub omitted: u32,
    pub sig: u64,
    /// The client already has every entry as its record says.
    pub settled: bool,
    listed: Vec<ObjId>,
    members: crate::fast::HashSet<ObjId>,
    valid: bool,
    epoch: u32,
    pass: u32,
    stale_rev: u64,
    collected_at: u64,
}

pub(super) type Entry = (ObjId, mirror::ScreenLoc, bool);

impl ScreenCache {
    /// Goes over `client.screen` again if the list or a record in it changed.
    pub(super) fn refresh(&mut self, vm: &mut Vm, client: ObjId, mirror: &mut mirror::Mirror) {
        if !self.holds(vm, client, mirror) {
            self.listed.clear();
            self.listed.extend(screen_list(vm, client).iter().flat_map(|list| list.borrow().items.iter().filter_map(Value::as_ref).collect::<Vec<_>>()));
            (self.entries, self.omitted, self.sig) = collect_entries(vm, client, mirror);
            self.members.clear();
            self.members.extend(self.listed.iter().copied());
            (self.valid, self.settled, self.epoch, self.collected_at) = (true, false, mirror.epoch, vm.tick_count);
        }
        (self.pass, self.stale_rev) = (mirror.pass(), mirror.stale_rev);
    }

    fn holds(&self, vm: &Vm, client: ObjId, mirror: &mirror::Mirror) -> bool {
        // Records nobody asks for are dropped, so they are asked for now and then.
        if !self.valid || self.epoch != mirror.epoch || vm.tick_count.saturating_sub(self.collected_at) > mirror::IDLE_TICKS / 2 { return false; }
        let same = match screen_list(vm, client) {
            Some(list) => list.borrow().items.iter().filter_map(Value::as_ref).eq(self.listed.iter().copied()),
            None => self.listed.is_empty(),
        };
        same && (self.stale_rev == mirror.stale_rev
            || mirror.dirty_ids_since(self.pass).is_some_and(|mut dirty| !dirty.any(|id| self.members.contains(&id))))
    }

    pub(super) fn has(&self, id: ObjId) -> bool {
        self.members.contains(&id)
    }
}

/// Collects deduplicated `client.screen` entries along with a hash signature of
/// `(id, screen_loc, has_visuals)` so unchanged views avoid rebuilding `extras`.
fn collect_entries(
    vm: &mut Vm,
    client: ObjId,
    mirror: &mut mirror::Mirror,
) -> (Vec<Entry>, u32, u64) {
    let Some(list) = screen_list(vm, client) else {
        return (Vec::new(), 0, 0);
    };
    let screen = list.borrow();
    if screen.items.is_empty() {
        return (Vec::new(), 0, 0);
    }
    let mut entries: Vec<Entry> = Vec::with_capacity(screen.items.len());
    let mut seen: Option<crate::fast::HashSet<ObjId>> = None;
    let mut omitted = 0u32;
    let mut h = foldhash::fast::FixedState::default().build_hasher();
    for id in screen.items.iter().filter_map(Value::as_ref) {
        let Some(record) = mirror.record(vm, id).filter(|record| record.kind.is_movable()) else { continue };
        if record.screen_loc == mirror::ScreenLoc::Bad { omitted |= OMIT_SCREEN; }
        let duplicate = if let Some(set) = &mut seen {
            !set.insert(id)
        } else if entries.iter().any(|(prev, ..)| *prev == id) {
            true
        } else {
            if entries.len() == 16 {
                let mut set: crate::fast::HashSet<ObjId> = entries.iter().map(|(prev, ..)| *prev).collect();
                set.insert(id);
                seen = Some(set);
            }
            false
        };
        if !duplicate {
            id.hash(&mut h);
            record.screen_loc.hash(&mut h);
            record.has_visuals.hash(&mut h);
            entries.push((id, record.screen_loc.clone(), record.has_visuals));
        }
    }
    entries.len().hash(&mut h);
    (entries, omitted, h.finish())
}

fn screen_list(vm: &Vm, client: ObjId) -> Option<crate::value::ListRef> {
    match vm.obj(client)?.vars.get_sym(sym::SCREEN) {
        Some(Value::List(list)) => Some(list.clone()),
        _ => None,
    }
}

const T_SCREEN: u16 = 118;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Member {
    kind: u8,
    pub id: u32,
    serial: u16,
    appearance: u32,
}

pub(super) fn members(order: &[ObjId], known: &known::Known, wire: &mut wire_ids::WireIds) -> Vec<Member> {
    order.iter().filter_map(|&id| {
        let placed = known.get(id)?.placed?;
        let kind = if placed.kind == T_MOB_POSITION { 3 } else { 2 };
        let id = wire.wire(id);
        Some(Member { kind, id, serial: wire.serial(id), appearance: placed.appearance })
    }).collect()
}

pub(super) fn update(previous: &[Member], current: &[Member], frames: &mut Vec<(u16, Vec<u8>)>) {
    if previous == current { return; }
    // The two-object capture always removes index zero, including successive
    // deletions in a single packet. IDs are unique in our membership list.
    // Keep any old suffix that already forms the new prefix. Even a middle
    // replacement can then use only observed remove-first and append records.
    let identity = |m: &Member| (m.kind, m.id, m.serial);
    let drop_count = current.first()
        .and_then(|first| previous.iter().position(|m| identity(m) == identity(first)))
        .filter(|&n| previous.len() - n <= current.len()
            && previous[n..].iter().zip(current).all(|(a, b)| identity(a) == identity(b)))
        .unwrap_or(previous.len());
    let keep_count = previous.len() - drop_count;
    let updates = previous[drop_count..].iter().zip(current)
        .filter(|(a, b)| a.appearance != b.appearance)
        .map(|(_, &member)| (3, Some(member)));
    let edits = std::iter::repeat_n((1, None), drop_count)
        .chain(updates)
        .chain(current[keep_count..].iter().copied().map(|m| (2, Some(m))));
    let mut body = Vec::new();
    for (op, member) in edits {
        let len = if member.is_some() { 14 } else { 9 };
        if body.len() + len > usize::from(u16::MAX) {
            frames.push((T_SCREEN, std::mem::take(&mut body)));
        }
        let end = (body.len() + len) as u16;
        body.push(op);
        push_u16(&mut body, end);
        if let Some(member) = member {
            body.push(member.kind);
            push_u32(&mut body, member.id);
            push_u16(&mut body, member.serial);
            push_u32(&mut body, member.appearance);
        } else {
            push_u32(&mut body, 0);
            push_u16(&mut body, 1);
        }
    }
    if !body.is_empty() { frames.push((T_SCREEN, body)); }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERIAL: u16 = 1;

    fn position(id: u32, serial: u16, appearance: u32) -> Vec<u8> {
        let mut objects = streams::Stream::new(T_OBJ_POSITION, None);
        objects.place(id, serial, None, &streams::Placed { kind: T_OBJ_POSITION, on_map: false, position: [0; 3], dir: 2, offset: [0; 4], step: streams::DEFAULT_STEP, appearance });
        let mut frames = Vec::new();
        objects.finish(false, &mut frames);
        frames.pop().unwrap().1
    }

    fn membership(previous: &[Member], current: &[Member]) -> (u16, Vec<u8>) {
        let mut frames = Vec::new();
        update(previous, current, &mut frames);
        assert_eq!(frames.len(), 1);
        frames.pop().unwrap()
    }

    // DreamDaemon 516.1688, Ratwood camera fixture, stage 0.
    // protocol-baselines/stock/frames.jsonl: S->C frames 17 (38) and 25 (8).
    // Both include the same appearance ID. The movable's ID and serial differ.
    #[test]
    fn stock_indicator_appearance_and_binding() {
        let mut app = parse_appearance(r#"{"s":"jacket","l":3}"#);
        app.screen_loc = "1,1".into();
        let mut body = encode_appearance("indicator", Some(2), 4, &app, &[], &Default::default());
        body[..4].copy_from_slice(&9u32.to_le_bytes());
        assert_eq!(body, [
            9,0,0,0,105,110,100,105,99,97,116,111,114,0,0,2,0,0,0,106,97,99,
            107,101,116,0,105,0,0,32,0,32,0,0,0,0,0,2,4,2,0,0,0,0,1,255,255,
            0,0,0,0,0,0,0,0,0,0,64,64,49,44,49,0,0,
        ]);
        assert_eq!(position(2, 5, 9), [
            1,0,1,2,0,0,0,5,0,255,255,255,255,255,255,1,2,0,0,0,5,0,255,255,
            0,0,1,2,0,0,0,5,0,2,1,2,0,0,0,5,0,9,0,0,0,1,2,0,0,0,5,0,0,0,0,0,
            0,0,0,0,0,0,0,0,0,
        ]);
        // Toggle-only 516.1688 fixture. Stages 0/2/5 add the same object;
        // stages 1/4 remove the first and only list entry.
        let member = Member { kind: 2, id: 2, serial: 5, appearance: 9 };
        assert_eq!(membership(&[], &[member]), (118, vec![2,14,0,2,2,0,0,0,5,0,9,0,0,0]));
        assert_eq!(membership(&[member], &[]), (118, vec![1,9,0,0,0,0,0,1,0]));
    }

    #[test]
    fn stock_two_indicator_membership() {
        let a = Member { kind: 2, id: 2, serial: 5, appearance: 9 };
        let b = Member { kind: 2, id: 3, serial: 6, appearance: 10 };
        // Stages 3, 4 and 5 of the stock two-HUD room. The second word in
        // each record points to its end relative to the start of this frame.
        assert_eq!(membership(&[b], &[a,b]), (118, vec![
            1,9,0,0,0,0,0,1,0, 2,23,0,2,2,0,0,0,5,0,9,0,0,0,
            2,37,0,2,3,0,0,0,6,0,10,0,0,0,
        ]));
        assert_eq!(membership(&[a,b], &[]), (118, vec![
            1,9,0,0,0,0,0,1,0, 1,18,0,0,0,0,0,1,0,
        ]));
        assert_eq!(membership(&[], &[b,a]), (118, vec![
            2,14,0,2,3,0,0,0,6,0,10,0,0,0, 2,28,0,2,2,0,0,0,5,0,9,0,0,0,
        ]));
    }

    #[test]
    fn full_screen_replacement_resets_end_offsets_at_frame_boundary() {
        let previous: Vec<_> = (0..5000u32)
            .map(|id| Member { kind: 2, id, serial: SERIAL, appearance: 1 }).collect();
        let current: Vec<_> = previous.iter().map(|m| Member { appearance: 2, ..*m }).collect();
        let mut frames = Vec::new();
        update(&previous, &current, &mut frames);
        assert_eq!(frames.len(), 2);
        let mut edits = 0;
        for (kind, body) in frames {
            assert_eq!(kind, T_SCREEN);
            let mut pos = 0;
            while pos < body.len() {
                let end = usize::from(u16::from_le_bytes([body[pos + 1], body[pos + 2]]));
                let (op, len) = (3, 14);
                assert_eq!((body[pos], end), (op, pos + len));
                pos = end;
                edits += 1;
            }
            assert_eq!(pos, body.len());
        }
        assert_eq!(edits, current.len());
    }

    #[test]
    fn private_screen_updates_without_map_changes() {
        use crate::net::{Login, WsOut, WsPayload};
        use std::sync::mpsc::{channel, Receiver};

        let root = tempfile::tempdir().unwrap();
        let dme = root.path().join("hud.dme");
        std::fs::write(root.path().join("garments.dmi"),
            include_bytes!("../../../../tests/native/garments.dmi")).unwrap();
        std::fs::write(&dme, r#"/world
    maxx = 1
    maxy = 1
    maxz = 1
/mob/New()
    loc = locate(1,1,1)
    ..()
/obj/indicator
    icon = 'garments.dmi'
    icon_state = "jacket"
    screen_loc = "1,1"
"#).unwrap();
        let ctx: &'static dm::Context = Box::leak(Box::default());
        let pp = dm::preprocessor::Preprocessor::new(ctx, dme).unwrap();
        let mut parser = dm::parser::Parser::new(ctx, dm::indents::IndentProcessor::new(ctx, pp.collect::<Vec<_>>()));
        parser.enable_procs();
        let (fatal, tree) = parser.parse_object_tree_2();
        assert!(!fatal);
        let mut vm = Vm::new(ctx, Box::leak(Box::new(tree)), root.path().into(), Default::default());
        vm.ext.native_resources = Some(crate::byond_resources::Resources::load(
            root.path(), vec!["garments.dmi".into()], &root.path().join("hud.rsc"), false,
        ).unwrap().into());
        vm.boot(&[]).unwrap();
        let connect = |vm: &mut Vm, key: &str| {
            let (tx, rx) = channel();
            let login = Login { key: key.into(), locale: "en".into(), address: "127.0.0.1".into(),
                token: String::new(), cid: String::new(), view_delta: false };
            (vm.connect(&login, WsOut::from_native_channel(tx)), rx)
        };
        let (owner, first) = connect(&mut vm, "First");
        let (other, second) = connect(&mut vm, "Second");
        let view = |vm: &mut Vm, client, rx: &Receiver<WsPayload>| {
            vm.send_native_view(client);
            rx.try_iter().filter_map(|p| match p {
                WsPayload::Native(kind, body) => Some((kind, body)), _ => None,
            }).collect::<Vec<_>>()
        };
        view(&mut vm, owner, &first);
        view(&mut vm, other, &second);
        let ty = vm.tree.find("/obj/indicator").unwrap().index();
        let id = vm.create(ty, Vec::new(), Value::Null).unwrap();
        let screen = || Value::list(vec![Value::Ref(id), Value::Ref(id)]);
        vm.set_var(&Value::Ref(owner), "screen", screen()).unwrap();
        let added = view(&mut vm, owner, &first);
        assert_eq!(added.iter().filter(|(k, _)| *k == T_OBJ_POSITION).count(), 1);
        let definition = added.iter().position(|(k, b)| *k == T_APPEARANCE && b.ends_with(b"1,1\0\0")).unwrap();
        let app = u32::from_le_bytes(added[definition].1[..4].try_into().unwrap());
        let wire = vm.clients[&owner].native.as_ref().unwrap().wire_id(id).unwrap();
        let member = Member { kind: 2, id: wire, serial: SERIAL, appearance: app };
        let add = membership(&[], &[member]);
        let screen_frame = added.iter().position(|f| f == &add).unwrap();
        let binding = added.iter().position(|f| f == &(T_OBJ_POSITION, position(wire, SERIAL, app))).unwrap();
        assert!(definition < screen_frame && screen_frame < binding);
        assert!(view(&mut vm, owner, &first).is_empty());
        assert!(view(&mut vm, other, &second).is_empty());
        assert!(!vm.view_contains(other, id));

        vm.set_var(&Value::Ref(id), "screen_loc", Value::str("2:3,4:5")).unwrap();
        let moved = view(&mut vm, owner, &first);
        assert!(moved.iter().any(|(k, b)| *k == T_APPEARANCE && b.ends_with(b"2:3,4:5\0\0")));
        vm.set_var(&Value::Ref(owner), "screen", Value::list(Vec::new())).unwrap();
        let removed = view(&mut vm, owner, &first);
        assert!(removed.contains(&membership(&[member], &[])));
        assert!(removed.iter().any(|(k, b)| *k == T_OBJ_POSITION
            && b.starts_with(&[1, 1]) && b[2..6] == wire.to_le_bytes()));
        assert!(!vm.view_contains(owner, id));

        // Stock retains screen membership even before screen_loc is assigned.
        let unplaced = vm.create(ty, Vec::new(), Value::Null).unwrap();
        vm.set_var(&Value::Ref(unplaced), "screen_loc", Value::Null).unwrap();
        vm.set_var(&Value::Ref(owner), "screen", Value::list(vec![Value::Ref(unplaced)])).unwrap();
        let (members, omitted) = collect(&mut vm, owner, &mut Default::default(), &mut HashMap::default());
        assert_eq!((members, omitted), (vec![unplaced], 0));
    }
}
