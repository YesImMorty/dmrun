use super::lifecycle_tests::{connect, create, packets, room_from, view};
use super::*;
use crate::byond_media::{decode_animate, AnimatePacket};
use crate::net::WsPayload;
use std::sync::mpsc::Receiver;

const DM: &str = r##"
/client/authenticate = 0
/world
    maxx = 5
    maxy = 5
    view = 2
/turf/icon = 'equipment.dmi'
/obj/thing
    icon = 'equipment.dmi'
    icon_state = "badge"
    var/list/filter_cache = list()
/mob/Login()
    ..()
    loc = locate(3,3,1)
/obj/thing/proc/use_cache()
    filters = filter_cache
/obj/thing/proc/clear()
    filters = null
/obj/thing/proc/wib(i, x, y, size, roll, t)
    filter_cache += filter(type = "wave", name = "wibbly-[i]", x = x, y = y, size = size, offset = roll)
    filters = filter_cache
    var/f = filters["wibbly-[i]"]
    animate(f, offset = roll, time = 0, loop = -1, flags = ANIMATION_PARALLEL, tag = "wibbly-[i]")
    animate(offset = roll - 1, time = t)
/obj/thing/proc/three()
    wib(1, 10, 20, 2, 0.5, 20)
    wib(2, -15, 5, 1, 0.25, 12)
    wib(3, 5, -25, 1.5, 0.75, 16)
/obj/thing/proc/stop(i, drop)
    animate(filters["wibbly-[i]"], tag = "wibbly-[i]")
    if(!drop)
        return
    var/list/kept = list()
    for(var/f in filter_cache)
        if(f:name != "wibbly-[i]")
            kept += f
    filter_cache = kept
    filters = filter_cache
/obj/thing/proc/stealth()
    animate(src, alpha = 200, time = 5)
    wib(1, 10, 20, 2, 0.5, 20)
    wib(2, -15, 5, 1, 0.25, 12)
/obj/thing/proc/fade(a)
    animate(src, alpha = a, time = 5)
/obj/thing/proc/halt()
    animate(src)
/obj/thing/proc/bob()
    animate(src, pixel_y = 8, time = 10, loop = -1)
/obj/thing/proc/kinds()
    filters += filter(type = "drop_shadow", name = "s", x = 1, y = 2, size = 1, offset = 1, color = "#ff000080")
    animate(filters["s"], x = 4, y = 5, size = 6, offset = 2, color = "#00ff00", time = 10)
    filters += filter(type = "color", name = "c", color = list(1,0,0, 0,1,0, 0,0,1))
    animate(filters["c"], color = list(0,1,0, 0,0,1, 1,0,0), time = 10, flags = ANIMATION_PARALLEL)
    filters += filter(type = "rays", name = "r", size = 10, color = "#0000ff", offset = 1, density = 5, threshold = 0.25, factor = 0.1)
    animate(filters["r"], offset = 5, density = 9, threshold = 0.5, factor = 0.9, time = 10, flags = ANIMATION_PARALLEL)
/obj/thing/proc/more_kinds()
    filters += filter(type = "outline", name = "o", size = 1, color = "#ff0000", alpha = 40)
    animate(filters["o"], alpha = 200, time = 10)
    filters += filter(type = "color", name = "c", color = list(1,0,0, 0,1,0, 0,0,1))
    animate(filters["c"], alpha = 0.5, time = 10, flags = ANIMATION_PARALLEL)
    filters += filter(type = "bloom", name = "b", threshold = "#ffffff", size = 1, offset = 1)
    animate(filters["b"], threshold = "#102030", size = 4, time = 10, flags = ANIMATION_PARALLEL)
    filters += filter(type = "ripple", name = "r", x = 1, y = 2, size = 3, radius = 4, falloff = 1, repeat = 2)
    animate(filters["r"], radius = 40, falloff = 3, repeat = 5, time = 10, flags = ANIMATION_PARALLEL)
    filters += filter(type = "layer", name = "l", icon = 'equipment.dmi', color = "#ff0000")
    animate(filters["l"], transform = matrix(2, 0, 1, 0, 2, 3), color = "#00ff0080", x = 5, time = 10, flags = ANIMATION_PARALLEL)
/obj/thing/proc/numbers(step)
    switch(step)
        if(1)
            for(var/i in 1 to 3)
                filters += filter(type = "wave", x = i, size = 1)
        if(2)
            filters -= filters[3]
            filters += filter(type = "wave", x = 4, size = 1)
        if(3)
            filters -= filters[2]
            filters += filter(type = "wave", x = 5, size = 1)
        if(4)
            filters[1] = filter(type = "wave", x = 6, size = 1)
        if(5)
            filters = list(filter(type = "wave", x = 7, size = 1), filters[2])
        if(6)
            filters = null
            filters += filter(type = "wave", x = 8, size = 1)
/obj/thing/proc/named(step)
    switch(step)
        if(1)
            filter_cache += filter(type = "wave", name = "wibbly-1", x = 1, size = 1)
            filters = filter_cache
            filter_cache += filter(type = "wave", name = "wibbly-2", x = 2, size = 1)
        if(2)
            filter_cache.Insert(1, filter(type = "wave", name = "front", x = 3, size = 1))
        if(3)
            filter_cache[2] = filter(type = "wave", name = "wibbly-1", x = 4, size = 1)
        if(4)
            filter_cache.Cut(1, 2)
    filters = filter_cache
/obj/thing/proc/unnamed()
    filters += filter(type = "wave", x = 10, y = 20, size = 2, offset = 0.5)
    filters += filter(type = "wave", x = -10, y = 5, size = 1, offset = 0.25)
    animate(filters[2], offset = 0.25, time = 0, loop = -1, flags = ANIMATION_PARALLEL)
    animate(offset = -0.75, time = 12)
    filters -= filters[1]
/obj/thing/proc/interleaved_filter()
    animate(filters["w1"], offset = 1.5, time = 10, flags = ANIMATION_PARALLEL)
/obj/thing/proc/interleaved()
    filters += filter(type = "wave", name = "w1", x = 5, size = 1, offset = 0.5)
    animate(src, alpha = 200, time = 5)
    interleaved_filter()
    animate(alpha = 120, time = 7)
    animate(src, alpha = 80, time = 9, flags = ANIMATION_CONTINUE)
/obj/thing/proc/continue_no_match()
    filters += filter(type = "wave", name = "w1", x = 5, size = 1, offset = 0.5)
    filters += filter(type = "wave", name = "w2", x = 6, size = 1, offset = 0.25)
    animate(filters["w1"], offset = 1.5, time = 10)
    animate(filters["w2"], offset = 1.25, time = 6, flags = ANIMATION_CONTINUE)
/obj/thing/proc/replace_named_continue()
    filters += filter(type = "wave", name = "w1", x = 1, size = 1, offset = 0.5)
    animate(filters["w1"], offset = 1.0, time = 10)
    filters["w1"] = filter(type = "wave", name = "w1", x = 1, size = 1, offset = 1.0)
    animate(filters["w1"], offset = 2.0, time = 5, flags = ANIMATION_CONTINUE)
/obj/thing/proc/replace_named_parallel_continue()
    filters += filter(type = "wave", name = "w1", x = 1, size = 1, offset = 0.5)
    animate(filters["w1"], offset = 1.0, time = 10)
    filters["w1"] = filter(type = "wave", name = "w1", x = 1, size = 1, offset = 1.0)
    animate(filters["w1"], offset = 2.0, time = 5, flags = ANIMATION_PARALLEL | ANIMATION_CONTINUE)
/obj/thing/proc/stop_parallel()
    filters += filter(type = "wave", name = "w1", x = 1, size = 1, offset = 0.5)
    animate(src, alpha = 200, time = 10)
    animate(filters["w1"], offset = 1.5, time = 10, flags = ANIMATION_PARALLEL)
    animate(src, flags = ANIMATION_PARALLEL)
    animate(src, flags = ANIMATION_CONTINUE)
"##;

/// A chain without the ids each server picks for itself.
#[derive(Debug, PartialEq)]
struct Chain {
    start: f32,
    loops: i32,
    replaces: bool,
    link: u32,
    /// Time, easing and the animated filter's bytes at both ends.
    steps: Vec<(f32, u8, Vec<u8>, Vec<u8>)>,
}

struct Room {
    _root: tempfile::TempDir,
    vm: Vm,
    client: ObjId,
    rx: Receiver<WsPayload>,
    thing: ObjId,
    bodies: HashMap<u32, Vec<u8>>,
}

impl Room {
    fn new() -> Self {
        let (_root, mut vm) = room_from(DM);
        let (client, rx) = connect(&mut vm, "owner");
        let thing = create(&mut vm, "/obj/thing");
        let tile = vm.grid.get(&(4, 3, 1)).copied();
        vm.relocate(thing, tile);
        let mut room = Room { _root, vm, client, rx, thing, bodies: HashMap::default() };
        room.frames();
        room
    }

    fn call(&mut self, name: &str, args: &[f32]) {
        let args = args.iter().map(|&n| (None, Value::Num(n))).collect();
        self.vm.call_proc(Value::Ref(self.thing), name, args, Value::Null).unwrap();
    }

    fn frames(&mut self) -> Vec<(u16, Vec<u8>)> {
        let frames = view(&mut self.vm, self.client, &self.rx);
        remember(&mut self.bodies, frames.iter().filter(|f| f.0 == T_APPEARANCE).map(|f| f.1.clone()));
        frames
    }

    fn packet(&mut self) -> Option<AnimatePacket> {
        let mut sent = packets(&self.frames());
        assert!(sent.len() < 2);
        sent.pop()
    }

    fn chains(&mut self, names: &[&str]) -> Vec<Chain> {
        let ids: Vec<u32> = names.iter().map(|n| filter_name_id(n)).collect();
        chains(&self.packet().expect("an animation"), &self.bodies, &ids)
    }

    /// Number and x of the waves the thing shows now.
    fn waves(&mut self) -> Vec<(u8, f32)> {
        let frames = self.frames();
        let (_, body) = frames.iter().find(|f| f.0 == T_APPEARANCE).expect("an appearance");
        let first = body.windows(7).position(|w| w[0] == 5 && w[1] < 10 && w[6] == 0x3d).unwrap();
        body[first..].chunks_exact(WAVE).take_while(|w| w[0] == 5).map(|w| (w[1], f32::from_le_bytes(w[11..15].try_into().unwrap()))).collect()
    }
}

const WAVE: usize = 25;

fn remember(bodies: &mut HashMap<u32, Vec<u8>>, defined: impl Iterator<Item = Vec<u8>>) {
    for body in defined {
        bodies.insert(u32::from_le_bytes(body[..4].try_into().unwrap()), body);
    }
}

fn captured(bodies: &[&str], packet: &str, ids: &[u32]) -> Vec<Chain> {
    let mut known = HashMap::default();
    remember(&mut known, bodies.iter().map(|b| hex(b)));
    chains(&decode_animate(&hex(packet)).unwrap(), &known, ids)
}

/// The chains still running. DreamDaemon also repeats the finished ones.
fn chains(packet: &AnimatePacket, bodies: &HashMap<u32, Vec<u8>>, ids: &[u32]) -> Vec<Chain> {
    let mut out: Vec<Chain> = Vec::new();
    for (index, step) in packet.steps.iter().enumerate() {
        let replace = step.step_ext.map(|(flags, start)| { assert_eq!(flags, 0x4000); start });
        if index == 0 || step.flags != 0 {
            let link = step.chain_target.unwrap();
            out.push(Chain {
                start: replace.or(step.start_offset_ds).unwrap_or(packet.elapsed_ds),
                loops: step.loops,
                replaces: replace.is_some(),
                link: ids.iter().position(|&id| id == link).map_or(link, |at| at as u32 + 1),
                steps: Vec::new(),
            });
        }
        let (from, to) = (&bodies[&step.from_app][4..], &bodies[&step.to_app][4..]);
        let (a, b) = changed_filter(from, to, ids);
        out.last_mut().unwrap().steps.push((step.duration_ds, step.easing, a, b));
    }
    out.retain(|c| c.loops < 0 || c.start + c.steps.iter().map(|s| s.0).sum::<f32>() > 0.);
    out
}

/// The one filter two appearances differ in, its name id replaced by its place in `ids`.
fn changed_filter(from: &[u8], to: &[u8], ids: &[u32]) -> (Vec<u8>, Vec<u8>) {
    let Some(first) = from.iter().zip(to).position(|(a, b)| a != b) else { return Default::default() };
    for (place, id) in ids.iter().enumerate() {
        let name = id.to_le_bytes();
        let Some(at) = from.windows(4).position(|w| w == name) else { continue };
        let (from, to) = (&from[at - 2..], &to[at - 2..]);
        let a = filter_len(from);
        if (at - 2..at - 2 + a).contains(&first) {
            let b = filter_len(to);
            assert_eq!(from[a..], to[b..], "more than one filter changes");
            return [&from[..a], &to[..b]].map(|bytes| {
                let mut bytes = bytes.to_vec();
                bytes[2..6].copy_from_slice(&(place as u32 + 1).to_le_bytes());
                bytes
            }).into();
        }
    }
    Default::default()
}

fn filter_len(filter: &[u8]) -> usize {
    match filter[0] {
        2 => 17,
        3 => 27,
        5 => WAVE,
        6 => 36,
        9 => 92,
        12 => 120,
        13 => if filter[106] == 0 { 107 } else { 131 },
        14 => 19,
        kind => panic!("filter {kind}"),
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

// What DreamDaemon 516.1689 sent for the same DM code.
const WIBBLY_APPS: &[&str] = &[
    "0b00000041414100000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000030501c50100003d00000040000020410000a0410000003f00000502c20100003d0000803f000070c10000a0400000803e00000503c70100003d0000c03f0000a0400000c8c1000080be0000",
    "0700000041414100000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000010501c50100003d00000040000020410000a0410000003f0000",
    "0600000041414100000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000010501c50100003d00000040000020410000a041000000bf0000",
    "0800000041414100000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000020501c50100003d00000040000020410000a0410000003f00000502c20100003d0000803f000070c10000a0400000803e0000",
    "0900000041414100000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000020501c50100003d00000040000020410000a0410000003f00000502c20100003d0000803f000070c10000a040000040bf0000",
    "0a00000041414100000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000030501c50100003d00000040000020410000a0410000003f00000502c20100003d0000803f000070c10000a0400000803e00000503c70100003d0000c03f0000a0400000c8c10000403f0000",
];
const WIBBLY: &str = "0200000000020000000000010600070000000700000000000000ffffffff00000100c501000007000000060000000000a0410100000000009854080000000800000000000000ffffffff0004000000000200c201000008000000090000000000404101000000000000000a0000000a00000000000000ffffffff0004000000000300c70100000a0000000b000000000080410100000000006e65";
const WIBBLY_STOP: &str = "02000000000200000000c1010500070000000700000000000000ffffffff00000100c501000007000000060000000000a0410100000000009854080000000900000000000000010000000004000000c10200c20100000a0000000a00000000000000ffffffff0004000000c10300c70100000a0000000b000000000080410100000000006e65";
const STEALTH_APPS: &[&str] = &[
    "1500000053535300000000000062616467650074000020002000000000000204000000000001ffff00000000000000000000404000c0080000ffffffc8020501c30100003d00000040000020410000a0410000003f00000502c70100003d0000803f000070c10000a040000040bf0000",
    "0f00000053535300000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400000",
    "1100000053535300000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400040ffffffc8",
    "1200000053535300000000000062616467650074000020002000000000000204000000000001ffff00000000000000000000404000c0080000ffffffc8010501c30100003d00000040000020410000a0410000003f0000",
    "1300000053535300000000000062616467650074000020002000000000000204000000000001ffff00000000000000000000404000c0080000ffffffc8010501c30100003d00000040000020410000a041000000bf0000",
    "1400000053535300000000000062616467650074000020002000000000000204000000000001ffff00000000000000000000404000c0080000ffffffc8020501c30100003d00000040000020410000a0410000003f00000502c70100003d0000803f000070c10000a0400000803e0000",
    "1600000053535300000000000062616467650074000020002000000000000204000000000001ffff00000000000000000000404000c0080000ffffffb4020501c30100003d00000040000020410000a0410000003f00000502c70100003d0000803f000070c10000a040000040bf0000",
    "1700000053535300000000000062616467650074000020002000000000000204000000000001ffff00000000000000000000404000c0080000ffffffa0020501c30100003d00000040000020410000a0410000003f00000502c70100003d0000803f000070c10000a040000040bf0000",
];
const STEALTH: &str = "02010000000300000000000105000f000000110000000000a040010000000000030000000000120000001200000000000000ffffffff0004000000000400c301000012000000130000000000a0410100000000000000140000001400000000000000ffffffff0004000000000500c70100001400000015000000000040410100000000000000";
const STEALTH_FADE: &str = "02010000000300000080c00106000f000000110000000000a040010000000000030000000000120000001200000000000000ffffffff0004000080c00400c301000012000000130000000000a0410100000000000000140000001400000000000000ffffffff0004000080c00500c7010000140000001500000000004041010000000000000015000000160000000000a040010000000080004000000000060000000000";
const STEALTH_FADE_AGAIN: &str = "02010000000300000000c10107000f000000110000000000a040010000000000030000000000120000001200000000000000010000000004000000c10400c301000012000000130000000000a0410100000000000000140000001400000000000000010000000004000000c10500c7010000140000001500000000004041010000000000000015000000160000000000a0400100000000800040000080c006000000000016000000170000000000a040010000000080004000000000070000000000";
const KINDS_APPS: &[&str] = &[
    "2d00000046464600000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000030301e90100001f0000c04000ff00ff000080400000a040000000400901f9000000a00400000000000000000000803f000000000000000000000000000000000000803f000000000000803f0000000000000000000000000000000000000000000000000000803f000000000000000000000000000000000c01ec010000fd1c00000000204100000000000000000000a040030000001041000000000000000000000000000000000000000000000000000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000003f6666663f",
    "2900000046464600000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000010301e90100001f0000803fff0000800000803f000000400000803f",
    "2800000046464600000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000010301e90100001f0000c04000ff00ff000080400000a04000000040",
    "2a00000046464600000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000020301e90100001f0000c04000ff00ff000080400000a040000000400901f9000000a004000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f00000000000000000000000000000000",
    "2b00000046464600000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000020301e90100001f0000c04000ff00ff000080400000a040000000400901f9000000a00400000000000000000000803f000000000000000000000000000000000000803f000000000000803f0000000000000000000000000000000000000000000000000000803f00000000000000000000000000000000",
    "2c00000046464600000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000030301e90100001f0000c04000ff00ff000080400000a040000000400901f9000000a00400000000000000000000803f000000000000000000000000000000000000803f000000000000803f0000000000000000000000000000000000000000000000000000803f000000000000000000000000000000000c01ec010000fd1c00000000204100000000000000000000803f03000000a040000000000000000000000000000000000000000000000000000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803ecdcccc3d",
];
const KINDS: &str = "02050000000700000000000103002900000028000000000020410100000000000e00000000002a0000002b00000000002041010000000004000000000f00000000002c0000002d0000000000204101000000000400000000100000000000";
const MORE_KINDS_APPS: &[&str] = &[
    "0f00000054545400000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000050201bf010000230000803fff0000c800000901f9000000a004000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000003f000000000000000000000000000000000e01f80000001300008040102030ff0000803f0601c3010000fd080000000040400000803f000000400000204200000000a040000040400d01c4010000ac6700000000a040000000000000000000000000000000000000000000000000000000000000000000803f0000000000000000000000000000000000000000000000000000000000000000000000008180003f00000000000000000000000000000000000100000040000000000000803f000000000000004000004040",
    "0700000054545400000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000010201bf010000230000803fff0000280000",
    "0600000054545400000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000010201bf010000230000803fff0000c80000",
    "0800000054545400000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000020201bf010000230000803fff0000c800000901f9000000a004000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f00000000000000000000000000000000",
    "0900000054545400000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000020201bf010000230000803fff0000c800000901f9000000a004000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000003f00000000000000000000000000000000",
    "0a00000054545400000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000030201bf010000230000803fff0000c800000901f9000000a004000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000003f000000000000000000000000000000000e01f8000000130000803fffffffff0000803f",
    "0b00000054545400000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000030201bf010000230000803fff0000c800000901f9000000a004000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000003f000000000000000000000000000000000e01f80000001300008040102030ff0000803f",
    "0c00000054545400000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000040201bf010000230000803fff0000c800000901f9000000a004000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000003f000000000000000000000000000000000e01f80000001300008040102030ff0000803f0601c3010000fd080000000040400000803f00000040000080400000000000400000803f",
    "0d00000054545400000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000040201bf010000230000803fff0000c800000901f9000000a004000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000003f000000000000000000000000000000000e01f80000001300008040102030ff0000803f0601c3010000fd080000000040400000803f000000400000204200000000a04000004040",
    "0e00000054545400000000000062616467650074000020002000000000000204000000000001ffff0000000000000000000040400080080000050201bf010000230000803fff0000c800000901f9000000a004000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000803f000000000000000000000000000000000000003f000000000000000000000000000000000e01f80000001300008040102030ff0000803f0601c3010000fd080000000040400000803f000000400000204200000000a040000040400d01c4010000ac6700000000000000000000000000000000000000803f00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000803f000000000000000000000000000000000000",
];
const MORE_KINDS: &str = "0200000000020000000000010500070000000600000000002041010000000000010000000000080000000900000000002041010000000004000000000200000000000a0000000b00000000002041010000000004000000000300000000000c0000000d00000000002041010000000004000000000400000000000e0000000f0000000000204101000000000400000000050000000000";

#[test]
fn wibbly_filters_match_dreamdaemon() {
    let ids = [0x1c5, 0x1c2, 0x1c7];
    let names = ["wibbly-1", "wibbly-2", "wibbly-3"];
    let mut room = Room::new();
    room.call("three", &[]);
    let ours = room.chains(&names);
    assert_eq!(ours.len(), 3);
    assert_eq!(ours, captured(WIBBLY_APPS, WIBBLY, &ids));

    room.vm.time += 8.;
    room.call("stop", &[2., 0.]);
    assert_eq!(room.chains(&names), captured(WIBBLY_APPS, WIBBLY_STOP, &ids));

    room.call("stop", &[1., 1.]);
    room.call("stop", &[3., 1.]);
    assert_eq!(room.packet().unwrap().steps, []);
}

// The filter list is thrown away and built again on every change, its animations belong to the atom.
#[test]
fn filter_animations_outlive_the_filter_list() {
    let mut room = Room::new();
    room.call("three", &[]);
    let started = room.chains(&["wibbly-1", "wibbly-2", "wibbly-3"]);
    room.vm.time += 4.;
    room.call("use_cache", &[]);
    let rebuilt = room.chains(&["wibbly-1", "wibbly-2", "wibbly-3"]);
    assert_eq!(rebuilt.iter().map(|c| c.start).collect::<Vec<_>>(), [-4.; 3]);
    assert!(rebuilt.iter().zip(&started).all(|(a, b)| a.steps == b.steps));
    room.call("clear", &[]);
    assert_eq!(room.packet().unwrap().steps, []);
    room.vm.time += 4.;
    room.call("use_cache", &[]);
    assert_eq!(room.chains(&["wibbly-1", "wibbly-2", "wibbly-3"]).iter().map(|c| c.start).collect::<Vec<_>>(), [-8.; 3]);
}

#[test]
fn an_animation_of_the_atom_replaces_those_of_its_filters_like_dreamdaemon() {
    let ids = [0x1c3, 0x1c7];
    let names = ["wibbly-1", "wibbly-2"];
    let mut room = Room::new();
    room.call("stealth", &[]);
    assert_eq!(room.chains(&names), captured(STEALTH_APPS, STEALTH, &ids));
    room.vm.time += 4.;
    room.call("fade", &[180.]);
    assert_eq!(room.chains(&names), captured(STEALTH_APPS, STEALTH_FADE, &ids));
    room.vm.time += 4.;
    room.call("fade", &[160.]);
    let ours = room.chains(&names);
    assert_eq!(ours, captured(STEALTH_APPS, STEALTH_FADE_AGAIN, &ids));
    assert!(ours.iter().all(|c| c.loops == 1));
    room.call("halt", &[]);
    assert_eq!(room.packet().unwrap().steps, []);
}

// The loops must not come back once the animation that replaced them is over.
#[test]
fn replaced_filter_loops_end_with_their_cycle() {
    let mut room = Room::new();
    room.call("stealth", &[]);
    room.frames();
    room.vm.time += 4.;
    room.call("fade", &[180.]);
    assert_eq!(room.chains(&[]).len(), 4);
    room.vm.time += 6.;
    room.vm.tick();
    while room.rx.try_recv().is_ok() {}
    room.vm.clients.get_mut(&room.client).unwrap().native = Some(Default::default());
    let left = room.chains(&[]);
    assert_eq!(left.iter().map(|c| c.loops).collect::<Vec<_>>(), [1, 1]);
    room.vm.time += 20.;
    room.vm.tick();
    assert!(room.vm.ext.chains.is_empty());
}

#[test]
fn every_kind_of_filter_value_is_animated() {
    let mut room = Room::new();
    room.call("kinds", &[]);
    let ours = room.chains(&["s", "c", "r"]);
    assert!(ours.iter().all(|c| c.steps.iter().all(|s| s.2 != s.3)));
    assert_eq!(ours, captured(KINDS_APPS, KINDS, &[0x1e9, 0xf9, 0x1ec]));

    let mut room = Room::new();
    room.call("more_kinds", &[]);
    let ours = room.chains(&["o", "c", "b", "r", "l"]);
    assert!(ours.iter().all(|c| c.steps.iter().all(|s| s.2 != s.3)));
    assert_eq!(ours, captured(MORE_KINDS_APPS, MORE_KINDS, &[0x1bf, 0xf9, 0xf8, 0x1c3, 0x1c4]));
}

#[test]
fn a_looping_atom_animation_runs_next_to_its_filters() {
    let mut room = Room::new();
    room.call("bob", &[]);
    room.call("three", &[]);
    assert_eq!(room.chains(&[]).len(), 4);
    room.vm.time += 5.;
    for i in 1..=3 { room.call("stop", &[i as f32, 1.]); }
    let left = room.chains(&[]);
    assert_eq!((left.len(), left[0].loops, left[0].start), (1, -1, -5.));
}

// The numbers DreamDaemon 516.1689 gave in the same steps.
#[test]
fn filters_of_a_type_are_numbered_like_dreamdaemon() {
    let mut room = Room::new();
    for (step, wanted) in [
        (1, vec![(1, 1.), (2, 2.), (3, 3.)]),
        (2, vec![(1, 1.), (2, 2.), (3, 4.)]),
        (3, vec![(1, 1.), (3, 4.), (4, 5.)]),
        (4, vec![(5, 6.), (3, 4.), (4, 5.)]),
        (5, vec![(1, 7.), (3, 4.)]),
        (6, vec![(1, 8.)]),
    ] {
        room.call("numbers", &[step as f32]);
        assert_eq!(room.waves(), wanted, "step {step}");
    }
    room.call("clear", &[]);
    room.frames();
    for (step, wanted) in [
        (1, vec![(1, 1.), (2, 2.)]),
        (2, vec![(1, 3.), (1, 1.), (2, 2.)]),
        (3, vec![(1, 3.), (2, 4.), (2, 2.)]),
        (4, vec![(2, 4.), (2, 2.)]),
    ] {
        room.call("named", &[step as f32]);
        assert_eq!(room.waves(), wanted, "named step {step}");
    }
}

#[test]
fn an_unnamed_filter_keeps_its_animation_when_another_one_leaves() {
    let mut room = Room::new();
    room.call("unnamed", &[]);
    let packet = room.packet().unwrap();
    assert_eq!((packet.steps.len(), packet.steps[0].loops, packet.steps[1].duration_ds), (2, -1, 12.));
    let offset = |app: u32| {
        let body = &room.bodies[&app];
        let at = body.windows(7).position(|w| w == [5, 2, 0, 0, 0, 0, 0x3d]).unwrap();
        f32::from_le_bytes(body[at + 19..at + 23].try_into().unwrap())
    };
    assert_eq!((offset(packet.steps[1].from_app), offset(packet.steps[1].to_app)), (0.25, -0.75));
}

#[test]
fn interleaved_atom_and_filter_chains_do_not_cross_contaminate() {
    let mut room = Room::new();
    room.call("interleaved", &[]);
    let chains = &room.vm.ext.chains[&room.thing];
    assert_eq!(chains.len(), 2);
    assert!(chains[0].filter.is_none());
    let atom_times: Vec<f32> = chains[0].track.steps.iter().map(|s| s.time).collect();
    assert_eq!(atom_times, [5., 7., 9.]);
    assert_eq!(chains[1].filter.as_ref().map(|f| f.name.as_str()), Some("w1"));
    let filter_times: Vec<f32> = chains[1].track.steps.iter().map(|s| s.time).collect();
    assert_eq!(filter_times, [10.]);

    // ANIMATION_CONTINUE without a matching chain creates a separate chain instead of hijacking another filter's chain.
    let mut room = Room::new();
    room.call("continue_no_match", &[]);
    let chains = &room.vm.ext.chains[&room.thing];
    assert_eq!(chains.len(), 2);
    assert_eq!(chains[0].filter.as_ref().map(|f| f.name.as_str()), Some("w1"));
    assert_eq!(chains[0].track.steps.len(), 1);
    assert_eq!(chains[1].filter.as_ref().map(|f| f.name.as_str()), Some("w2"));
    assert_eq!(chains[1].track.steps.len(), 1);
}

#[test]
fn named_filter_replace_matches_animation_continue() {
    let mut room = Room::new();
    room.call("replace_named_continue", &[]);
    assert_eq!(room.vm.filter_numbers(room.thing).as_slice(), &[2]);
    let chains = &room.vm.ext.chains[&room.thing];
    assert_eq!(chains.len(), 1);
    let times: Vec<f32> = chains[0].track.steps.iter().map(|s| s.time).collect();
    assert_eq!(times, [10., 5.]);
    let packet = room.packet().unwrap();
    assert_eq!(packet.steps.len(), 2);
    assert_eq!((packet.steps[0].duration_ds, packet.steps[1].duration_ds), (10., 5.));

    let mut room = Room::new();
    room.call("replace_named_parallel_continue", &[]);
    let chains = &room.vm.ext.chains[&room.thing];
    assert_eq!(chains.len(), 2);
    assert_eq!(chains[0].track.start, 0.);
    assert_eq!(chains[1].track.start, 10.);
}

#[test]
fn untagged_stop_with_parallel_or_continue_preserves_running_chains() {
    let mut room = Room::new();
    room.call("stop_parallel", &[]);
    assert_eq!(room.vm.ext.chains[&room.thing].len(), 2);
    assert_eq!(room.chains(&["w1"]).len(), 2);
    room.call("halt", &[]);
    assert_eq!(room.packet().unwrap().steps, []);
}

#[test]
fn six_digit_hex_color_animation_preserves_explicit_filter_alpha() {
    let mut outline = parse_appearance(
        r##"{"filters":[{"type":"outline","name":"o","size":1,"color":"#ff000064","alpha":100}]}"##,
    )
    .filters
    .pop()
    .unwrap();
    assert_eq!(outline.alpha, 100);
    assert_eq!(outline.color_rgba, [255, 0, 0, 100]);
    patch_filter_var(&mut outline, "c", &serde_json::json!("#00ff00"));
    assert_eq!(outline.alpha, 100);
    assert_eq!(outline.color_rgba, [0, 255, 0, 100]);
    patch_filter_var(&mut outline, "c", &serde_json::json!("#0000ff40"));
    assert_eq!(outline.alpha, 0x40);
    assert_eq!(outline.color_rgba, [0, 0, 255, 0x40]);

    let mut bloom = parse_appearance(
        r##"{"filters":[{"type":"bloom","name":"b","threshold":"#ffffff","alpha":100}]}"##,
    )
    .filters
    .pop()
    .unwrap();
    assert_eq!(bloom.alpha, 100);
    patch_filter_var(&mut bloom, "threshold", &serde_json::json!("#102030"));
    assert_eq!(bloom.threshold_rgb, [0x10, 0x20, 0x30]);
    assert_eq!(bloom.alpha, 100);
    patch_filter_var(&mut bloom, "threshold", &serde_json::json!("#40506040"));
    assert_eq!(bloom.threshold_rgb, [0x40, 0x50, 0x60]);
    assert_eq!(bloom.alpha, 0x40);

    let mut color = parse_appearance(
        r#"{"filters":[{"type":"color","name":"c","color":[1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,0.5, 0,0,0,0]}]}"#,
    )
    .filters
    .pop()
    .unwrap();
    patch_filter_var(&mut color, "c", &serde_json::json!("#00ff00"));
    assert_eq!(color.color_matrix[5], 1.0);
    assert_eq!(color.color_matrix[15], 0.5);
}
