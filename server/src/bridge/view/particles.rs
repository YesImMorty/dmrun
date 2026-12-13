//! BYOND 516 entity particle records. The fixed block and each override have
//! independent lengths, so unfamiliar fields can be skipped at their boundary.
use super::{read_f32, Field, Reader, Result};
use serde_json::{json, Map, Value};

const MAX_CHOICES: usize = 64;

#[derive(Debug)]
pub(super) struct Particles {
    fields: Map<String, Value>,
    icons: Vec<(u32, f32)>,
}

impl Particles {
    pub(super) fn read(r: &mut Reader) -> Result<Option<Field>> {
        let handle = r.id()?;
        if handle == 0xffff {
            return Ok(Some(Field::Particles(None)));
        }
        let len = usize::from(r.word()?);
        let mut particles = Self::fixed(handle, Reader(r.take(len)?)).ok();
        loop {
            let field = r.word()?;
            if field == 0 {
                break;
            }
            let kind = r.byte()?;
            let len = usize::from(r.word()?);
            let data = Reader(r.take(len)?);
            if let Some(particles) = &mut particles {
                particles.apply_override(field, kind, data);
            }
        }
        Ok(particles.map(|particles| Field::Particles(Some(Box::new(particles)))))
    }

    fn fixed(handle: u32, mut r: Reader) -> Result<Self> {
        let mut fields = Map::new();
        fields.insert("id".into(), handle.into());
        for name in ["width", "height", "count"] {
            fields.insert(name.into(), r.word()?.into());
        }
        fields.insert("spawning".into(), json!(finite(&mut r)?));
        for name in ["bound1", "bound2", "gravity"] {
            fields.insert(name.into(), json!(floats::<3>(&mut r)?));
        }

        let components = usize::from(r.byte()?);
        let transform = (0..components)
            .map(|_| finite(&mut r))
            .collect::<Result<Vec<_>>>()?;
        if let [a, d, b, e, c, f] = transform.as_slice() {
            fields.insert("transform".into(), json!([a, b, c, d, e, f]));
        } else if matches!(components, 9 | 12 | 16 | 20) {
            fields.insert("transform".into(), json!(transform));
        }
        let count = usize::from(r.word()?);
        if count != 0 {
            let mut gradient = Reader(r.take(count * 8 + 2)?);
            if count <= 256 {
                let mut stops = Vec::with_capacity(count * 2 + 1);
                for _ in 0..count {
                    stops.push(json!(finite(&mut gradient)?));
                    stops.push(rgba(&mut gradient)?);
                }
                let flags = gradient.byte()?;
                let space = gradient.byte()?;
                if flags & 1 != 0 {
                    stops.push(json!("loop"));
                }
                if flags & !1 == 0 && space <= 3 {
                    fields.insert("gradient".into(), json!({"stops": stops, "space": space}));
                }
            }
        }
        r.end()?;
        Ok(Self {
            fields,
            icons: Vec::new(),
        })
    }

    fn apply_override(&mut self, field: u16, kind: u8, r: Reader) {
        let name = match field {
            0x002b if kind == 5 => {
                if let Ok(icons) = choices(r, |r| r.id()) {
                    self.icons = icons;
                }
                return;
            }
            0x002c if kind == 6 => {
                if let Ok(states) =
                    choices(r, |r| Ok(String::from_utf8_lossy(r.string()?).into_owned()))
                {
                    self.fields.insert("icon_state".into(), choice_json(states));
                }
                return;
            }
            0x00f2 => "color",
            0x0145 => "lifespan",
            0x0146 => "fade",
            0x0147 => "position",
            0x0148 => "velocity",
            0x014a => "color_change",
            0x014b => "friction",
            0x014c => "grow",
            0x014d => "scale",
            0x014e => "rotation",
            0x014f => "spin",
            0x0159 => "drift",
            0x015a => "fadein",
            _ => return,
        };
        if let Ok(value) = value(kind, r, 0) {
            self.fields.insert(name.into(), value);
        }
    }

    pub(super) fn json<'a>(&self, resolve_slot: &mut impl FnMut(u32) -> Option<&'a str>) -> Value {
        let mut fields = self.fields.clone();
        if !self.icons.is_empty() {
            // Keep the probability of an unavailable choice. It will draw a
            // dot until the resource installer can resolve its icon slot.
            let icons = self
                .icons
                .iter()
                .map(|&(slot, weight)| (resolve_slot(slot).unwrap_or(""), weight))
                .collect();
            fields.insert("icon".into(), choice_json(icons));
        }
        Value::Object(fields)
    }
}

fn finite(r: &mut Reader) -> Result<f32> {
    read_f32(r, "non-finite particle value")
}

fn floats<const N: usize>(r: &mut Reader) -> Result<[f32; N]> {
    let mut values = [0.0; N];
    for value in &mut values {
        *value = finite(r)?;
    }
    Ok(values)
}

fn rgba(r: &mut Reader) -> Result<Value> {
    let [r, g, b, a] = <[u8; 4]>::try_from(r.take(4)?).unwrap();
    Ok(json!(format!("#{r:02x}{g:02x}{b:02x}{a:02x}")))
}

fn choices<T>(
    mut r: Reader,
    mut read: impl FnMut(&mut Reader) -> Result<T>,
) -> Result<Vec<(T, f32)>> {
    if r.byte()? != 0 || r.0.len() > 8192 {
        return Err("unsupported particle choice header");
    }
    let count = usize::from(r.word()?);
    if count > MAX_CHOICES {
        return Err("particle choices exceed limit");
    }
    let mut choices = Vec::with_capacity(count);
    for _ in 0..count {
        choices.push((read(&mut r)?, finite(&mut r)?));
    }
    r.end()?;
    Ok(choices)
}

fn choice_json<T: serde::Serialize>(mut choices: Vec<(T, f32)>) -> Value {
    if choices.len() == 1 && choices[0].1 > 0.0 {
        json!(choices.pop().unwrap().0)
    } else {
        json!({"choices": choices})
    }
}

fn value(kind: u8, mut r: Reader, depth: usize) -> Result<Value> {
    if depth >= 8 {
        return Err("particle generator nesting exceeds limit");
    }
    let result = match kind {
        0 | 1 | 2 | 0x20 => {
            let rand = r.byte()?;
            let (name, a, b) = match kind {
                0 => ("num", json!(finite(&mut r)?), json!(finite(&mut r)?)),
                1 | 0x20 => {
                    let name = if kind == 1 { "vector" } else { "box" };
                    (
                        name,
                        json!(floats::<3>(&mut r)?),
                        json!(floats::<3>(&mut r)?),
                    )
                }
                _ => ("color", rgba(&mut r)?, rgba(&mut r)?),
            };
            if rand > 3 {
                return Err("unsupported particle generator distribution");
            }
            json!({"gen": name, "a": a, "b": b, "rand": rand})
        }
        0x21 => {
            // The stock radial and rectilinear samplers use distinct method
            // codes for each shape/distribution pair.
            const SHAPE_RAND: [[(&str, u8); 4]; 4] = [
                [("circle", 3), ("cube", 1), ("square", 2), ("cube", 0)],
                [("circle", 1), ("circle", 2), ("square", 1), ("sphere", 0)],
                [("sphere", 1), ("square", 3), ("square", 0), ("cube", 2)],
                [("circle", 0), ("sphere", 3), ("sphere", 2), ("cube", 3)],
            ];
            let family = usize::from(r.byte()?);
            let method = usize::from(r.byte()?);
            if r.byte()? != 0 {
                return Err("unsupported particle shape flags");
            }
            let &(name, rand) = SHAPE_RAND
                .get(family)
                .and_then(|row| row.get(method))
                .ok_or("unsupported particle shape generator")?;
            json!({"gen": name, "rand": rand, "a": finite(&mut r)?, "b": finite(&mut r)?})
        }
        4 => {
            if r.byte()? != 0 {
                return Err("unsupported particle generator operation");
            }
            let op = r.word()?;
            let of = operand(&mut r, depth + 1)?;
            let x = operand(&mut r, depth + 1)?;
            let operator = match op {
                0x3e => "+",
                0x3f => "-",
                0x40 => "*",
                0x41 => "/",
                0x6b if x.is_number() => {
                    r.end()?;
                    return Ok(json!({"turn": x, "of": of}));
                }
                _ => return Err("unsupported particle generator operator"),
            };
            json!({"op": operator, "x": x, "of": of})
        }
        0x80..=0x82 => {
            if r.byte()? != 0 {
                return Err("unsupported particle constant header");
            }
            match kind {
                0x80 => json!(finite(&mut r)?),
                0x81 => json!(floats::<3>(&mut r)?),
                _ => rgba(&mut r)?,
            }
        }
        _ => return Err("unsupported particle override encoding"),
    };
    r.end()?;
    Ok(result)
}

fn operand(r: &mut Reader, depth: usize) -> Result<Value> {
    let kind = r.byte()?;
    let len = usize::from(r.word()?);
    value(kind, Reader(r.take(len)?), depth)
}
