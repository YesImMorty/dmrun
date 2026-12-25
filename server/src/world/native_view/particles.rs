//! Section nine of the type 7/8 entity update. Every attachment carries a
//! complete snapshot, including when two owners share a particle datum.
use super::*;
use serde_json::Value as Json;
use std::collections::BTreeMap;

pub(super) type Attachments = BTreeMap<(u16, ObjId), Vec<u8>>;

fn number(v: &Json) -> Option<f32> {
    v.as_f64().map(|f| f as f32)
}
fn floats(buf: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
    for f in values {
        buf.extend(f.to_le_bytes());
    }
}
fn vector(v: &Json) -> Option<[f32; 3]> {
    if let Some(n) = number(v) {
        return Some([n; 3]);
    }
    let a = v.as_array()?;
    let mut vec = [0.; 3];
    for (out, v) in vec.iter_mut().zip(a) {
        *out = number(v)?;
    }
    Some(vec)
}
fn color(v: &Json) -> Option<[u8; 4]> {
    let c = crate::icons::parse_color(v.as_str()?)?;
    Some([c.r, c.g, c.b, c.a])
}
fn matrix(v: &Json) -> Option<[f32; 20]> {
    let nums: Vec<_> = v.as_array()?.iter().map(number).collect::<Option<_>>()?;
    if let [a, b, c, d, e, f] = nums[..] {
        return Some([
            a, d, 0., 0., b, e, 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., c, f, 0., 0.,
        ]);
    }
    expand_color_matrix(&nums)
}

/// Each nested generator has a type byte, u16 payload size and a payload
/// beginning with its distribution. Arithmetic recursively embeds operands.
fn generator(v: &Json) -> Option<(u8, Vec<u8>)> {
    let mut data = vec![v["rand"].as_u64().unwrap_or(0) as u8];
    let a = &v["a"];
    let b = &v["b"];
    let ty = if let Some(op) = v.get("op").or(v.get("turn")) {
        let (opcode, rhs) = if v.get("turn").is_some() {
            (0x6b, op)
        } else {
            (
                match op.as_str()? {
                    "+" => 0x3e,
                    "-" => 0x3f,
                    "*" => 0x40,
                    "/" => 0x41,
                    _ => return None,
                },
                &v["x"],
            )
        };
        push_u16(&mut data, opcode);
        for value in [&v["of"], rhs] {
            let (t, p) = generator(value)?;
            record(&mut data, t, &p)?;
        }
        4
    } else if let Some(gen) = v["gen"].as_str() {
        match gen {
            "num" => {
                floats(&mut data, [number(a)?, number(b)?]);
                0
            }
            "vector" | "box" => {
                floats(&mut data, vector(a)?);
                floats(&mut data, vector(b)?);
                if gen == "box" {
                    0x20
                } else {
                    1
                }
            }
            "circle" | "sphere" | "square" | "cube" => {
                push_u16(
                    &mut data,
                    match gen {
                        "circle" => 0,
                        "sphere" => 1,
                        "square" => 2,
                        _ => 3,
                    },
                );
                floats(
                    &mut data,
                    [number(a).unwrap_or(0.), number(b).unwrap_or(0.)],
                );
                0x21
            }
            "color" => {
                if let (Some(left), Some(right)) = (color(a), color(b)) {
                    data.extend(left);
                    data.extend(right);
                    2
                } else {
                    floats(&mut data, matrix(a)?);
                    floats(&mut data, matrix(b)?);
                    3
                }
            }
            _ => return None,
        }
    } else if let Some(n) = number(v) {
        floats(&mut data, [n]);
        0x80
    } else if let Some(c) = color(v) {
        data.extend(c);
        0x82
    } else if v.as_array()?.len() <= 3 {
        floats(&mut data, vector(v)?);
        0x81
    } else {
        floats(&mut data, matrix(v)?);
        0x83
    };
    Some((ty, data))
}
fn record(body: &mut Vec<u8>, ty: u8, data: &[u8]) -> Option<()> {
    let length = u16::try_from(data.len()).ok()?;
    body.push(ty);
    push_u16(body, length);
    body.extend(data);
    Some(())
}

fn choices(v: &Json, icon: bool, slot: &impl Fn(&str) -> Option<u32>) -> Option<(u8, Vec<u8>)> {
    let mut data = vec![0];
    let entry = |buf: &mut Vec<u8>, v: &Json, weight| -> Option<()> {
        let s = v.as_str()?;
        if icon {
            push_u32(buf, slot(s)?);
        } else {
            push_str(buf, s);
        }
        floats(buf, [weight]);
        Some(())
    };
    if let Some(items) = v["choices"].as_array() {
        push_u16(&mut data, u16::try_from(items.len()).ok()?);
        for pair in items {
            entry(&mut data, &pair[0], number(&pair[1])?)?;
        }
    } else {
        push_u16(&mut data, 1);
        entry(&mut data, v, 1.)?;
    }
    Some((if icon { 5 } else { 6 }, data))
}

fn gradient(v: &Json) -> Option<Vec<u8>> {
    let items = v.as_array().or_else(|| v["stops"].as_array())?;
    let mut stops = Vec::new();
    let mut at = None;
    let mut previous = items.iter().find_map(color);
    let mut repeat = false;
    for item in items {
        if let Some(n) = number(item) {
            if let Some(pos) = at.replace(n) {
                stops.push((Some(pos), previous?));
            }
        } else if item.as_str() == Some("loop") {
            repeat = true;
        } else {
            let rgba = color(item)?;
            stops.push((at.take(), rgba));
            previous = Some(rgba);
        }
    }
    if let Some(pos) = at {
        stops.push((Some(pos), previous?));
    }
    let mut data = Vec::new();
    push_u16(&mut data, u16::try_from(stops.len()).ok()?);
    if stops.is_empty() {
        return Some(data);
    }
    stops[0].0.get_or_insert(0.);
    let last = stops.iter().filter_map(|s| s.0).fold(1., f32::max);
    stops.last_mut()?.0.get_or_insert(last);
    let mut from = 0;
    for i in 0..stops.len() {
        if let Some(end) = stops[i].0 {
            let start = stops[from].0?;
            for j in from + 1..i {
                stops[j].0 = Some(start + (end - start) * (j - from) as f32 / (i - from) as f32);
            }
            from = i;
        }
    }
    for (at, rgba) in stops {
        floats(&mut data, [at?]);
        data.extend(rgba);
    }
    data.extend([u8::from(repeat), number(&v["space"]).unwrap_or(0.) as u8]);
    Some(data)
}

pub(super) fn definition(p: &Json, slot: impl Fn(&str) -> Option<u32>) -> Option<(Vec<u8>, bool)> {
    let mut fixed = Vec::new();
    for key in ["width", "height", "count"] {
        push_u16(&mut fixed, number(&p[key]).unwrap_or(100.) as u16);
    }
    floats(&mut fixed, [number(&p["spawning"]).unwrap_or(1.)]);
    for (key, default) in [("bound1", -1000.), ("bound2", 1000.), ("gravity", 0.)] {
        floats(&mut fixed, vector(&p[key]).unwrap_or([default; 3]));
    }
    let mut partial = false;
    let transform = &p["transform"];
    if let Some(m) = transform.as_array() {
        let mut nums: Vec<_> = m.iter().map(number).collect::<Option<_>>()?;
        if let [a, b, c, d, e, f] = nums[..] {
            nums = vec![a, d, b, e, c, f];
        }
        fixed.push(u8::try_from(nums.len()).ok()?);
        floats(&mut fixed, nums);
    } else {
        fixed.push(0);
    }
    if let Some(g) = gradient(&p["gradient"]).filter(|g| fixed.len() + g.len() <= u16::MAX as usize)
    {
        fixed.extend(g);
    } else {
        push_u16(&mut fixed, 0);
        partial |= !p["gradient"].is_null();
    }

    let id = u32::try_from(p["id"].as_u64()?).ok()?;
    let handle = if id >= 0xffff { id.checked_add(1)? } else { id };
    let mut body = handle.to_le_bytes().to_vec();
    push_u16(&mut body, u16::try_from(fixed.len()).ok()?);
    body.extend(fixed);
    for (key, tag) in [
        ("lifespan", 0x145),
        ("fade", 0x146),
        ("icon", 0x2b),
        ("icon_state", 0x2c),
        ("position", 0x147),
        ("velocity", 0x148),
        ("color", 0xf2),
        ("color_change", 0x14a),
        ("friction", 0x14b),
        ("drift", 0x14c),
        ("scale", 0x14d),
        ("rotation", 0x14e),
        ("spin", 0x14f),
        ("grow", 0x159),
        ("fadein", 0x15a),
    ] {
        let v = &p[key];
        if v.is_null() {
            continue;
        }
        let field = if matches!(key, "icon" | "icon_state") {
            choices(v, key == "icon", &slot)
        } else {
            generator(v)
        };
        if let Some((ty, data)) = field.filter(|(_, d)| d.len() <= u16::MAX as usize) {
            push_u16(&mut body, tag);
            record(&mut body, ty, &data)?;
        } else {
            partial = true;
        }
    }
    push_u16(&mut body, 0);
    Some((body, partial))
}

pub(super) fn update(
    previous: &Attachments,
    current: &Attachments,
    placed: impl Fn(ObjId) -> bool,
    wire: &wire_ids::WireIds,
    objects: &mut streams::Stream,
    mobs: &mut streams::Stream,
) {
    let detach = 0xffffu32.to_le_bytes();
    for (&(kind, id), data) in current
        .iter()
        .filter(|(key, v)| previous.get(key) != Some(*v))
        .map(|(k, v)| (k, v.as_slice()))
        .chain(
            previous
                .keys()
                .filter(|k| !current.contains_key(k) && placed(k.1))
                .map(|k| (k, &detach[..])),
        )
    {
        let Some(id) = wire.get(id) else { continue };
        let stream = if kind == T_MOB_POSITION { &mut *mobs } else { &mut *objects };
        stream.particles(id, wire.serial(id), data);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    /// Length of the definition at the start of `data`: fixed fields, then tagged records up to a zero tag.
    pub(in super::super) fn definition_len(data: &[u8]) -> usize {
        let word = |at: usize| usize::from(u16::from_le_bytes([data[at], data[at + 1]]));
        let mut at = 6 + word(4);
        while word(at) != 0 { at += 5 + word(at + 3); }
        at + 2
    }

    fn hex(s: &str) -> Vec<u8> {
        s.as_bytes()
            .chunks_exact(2)
            .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn stock_shared_particle_definition_mutation_and_removal() {
        // Same 516.1689 vector accepted by bridge/view.rs's entity reader.
        let p = json!({"id":0,"width":23,"count":41,"spawning":5.5,"icon":"obj.dmi","icon_state":"body"});
        let (def, partial) = definition(&p, |path| (path == "obj.dmi").then_some(1)).unwrap();
        assert!(!partial);
        assert_eq!(
            def,
            hex(concat!(
                "0000000031001700640029000000b04000007ac400007ac400007ac4",
                "00007a4400007a4400007a44000000000000000000000000000000",
                "2b00050b00000100010000000000803f2c00060c00000100626f6479000000803f0000"
            ))
        );
        let empty = Attachments::new();
        let mut attached = Attachments::new();
        for id in [7, 9] {
            attached.insert((8, ObjId(id)), def.clone());
        }
        // Objects 7 and 9 go on the wire as connection ids 1 and 2.
        let mut wire = wire_ids::WireIds::default();
        for id in [7, 9] { wire.wire(ObjId(id)); }
        let sent = |old: &Attachments, new: &Attachments| {
            let mut objects = streams::Stream::new(T_OBJ_POSITION, None);
            let mut mobs = streams::Stream::new(T_MOB_POSITION, None);
            update(old, new, |_| true, &wire, &mut objects, &mut mobs);
            let mut frames = Vec::new();
            objects.finish(false, &mut frames);
            mobs.finish(false, &mut frames);
            frames
        };
        let frames = sent(&empty, &attached);
        assert_eq!(frames.len(), 1);
        let mut both = vec![1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2];
        for id in [1u8, 2] {
            both.extend([id, 0, 0, 0, 1, 0]);
            both.extend(&def);
        }
        both.push(0);
        assert_eq!(frames[0], (8, both));
        assert!(sent(&attached, &attached).is_empty());
        let mut changed = p;
        changed["spawning"] = json!(2.);
        let mut after = attached.clone();
        after.insert((8, ObjId(7)), definition(&changed, |_| Some(1)).unwrap().0);
        after.remove(&(8, ObjId(9)));
        let frames = sent(&attached, &after);
        assert_eq!(frames.len(), 1);
        assert_eq!(&frames[0].1[17 + 12..17 + 16], 2f32.to_le_bytes());
        assert!(frames[0].1.ends_with(&hex("020000000100ffff000000")));
    }

    #[test]
    fn stock_extended_definition_includes_transform_gradient_and_generators() {
        // Captured on 516.1689 with matrix(1,2,3,4,5,6), two color stops
        // and independent num/box generators. Verify the complete fixed block
        // and walk the TLV stream to its terminator.
        let p = json!({"id":0,"width":37,"height":88,"count":12345,"spawning":6.75,
            "bound1":[-2,-4,-6],"bound2":[2,4,6],"gravity":[3,5,7],
            "transform":[1,2,3,4,5,6],"gradient":["#ff0000","#0000ff"],
            "lifespan":{"gen":"num","a":1,"b":3,"rand":1},
            "position":{"gen":"box","a":[1,2,3],"b":[6,7,8],"rand":0}});
        let (body, partial) = definition(&p, |_| None).unwrap();
        assert!(!partial);
        let size = u16::from_le_bytes(body[4..6].try_into().unwrap()) as usize;
        assert_eq!(size, 91);
        assert_eq!(
            &body[6..6 + size],
            hex(concat!(
                "2500580039300000d840000000c0000080c00000c0c0",
                "00000040000080400000c040000040400000a0400000e040",
                "060000803f00008040000000400000a040000040400000c040",
                "020000000000ff0000ff0000803f0000ffff0000"
            ))
        );
        let mut rest = &body[6 + size..];
        for (tag, ty, payload) in [
            (0x145u16, 0, "010000803f00004040"),
            (
                0x147,
                0x20,
                "000000803f00000040000040400000c0400000e04000000041",
            ),
        ] {
            assert_eq!(rest[..2], tag.to_le_bytes());
            assert_eq!(rest[2], ty);
            let n = u16::from_le_bytes(rest[3..5].try_into().unwrap()) as usize;
            assert_eq!(&rest[5..5 + n], hex(payload));
            rest = &rest[5 + n..];
        }
        assert_eq!(rest, &[0, 0]);
    }

    #[test]
    fn stock_weighted_states_gradient_flags_and_generator_arithmetic() {
        let value = json!({"choices":[["a",2],["be",3]]});
        assert_eq!(
            choices(&value, false, &|_| None),
            Some((6, hex("00020061000000004062650000004040")))
        );
        let gradient_spec = json!({"stops":[2,"#abcd",7,"#fff","loop"],"space":2.0});
        assert_eq!(
            gradient(&gradient_spec).unwrap(),
            hex("020000000040aabbccdd0000e040ffffffff0102")
        );
        let composite = json!({"op":"+","of":{"op":"*","of":{"gen":"box","a":[1,2,3],"b":[4,5,6],"rand":0},"x":2},"x":[3,4,5]});
        assert_eq!(
            generator(&composite),
            Some((
                4,
                hex(concat!(
                    "003e00042700004000201900000000803f0000004000004040",
                    "000080400000a0400000c0408005000000000040810d000000004040000080400000a040"
                ))
            ))
        );
    }
}
