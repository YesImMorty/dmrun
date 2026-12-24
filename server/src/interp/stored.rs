use super::*;

/// Whether BYOND keeps a converted form of what DM code writes to this var.
/// Fractions in `pixel_*` and `step_*` stay as written, clients may use them.
#[inline]
pub(crate) fn converts_on_write(sym: Sym) -> bool {
    matches!(
        sym,
        sym::ALPHA
            | sym::ANIMATE_MOVEMENT
            | sym::APPEARANCE_FLAGS
            | sym::BLEND_MODE
            | sym::BOUND_HEIGHT
            | sym::BOUND_WIDTH
            | sym::BOUND_X
            | sym::BOUND_Y
            | sym::DENSITY
            | sym::DESC
            | sym::GLIDE_SIZE
            | sym::ICON
            | sym::ICON_STATE
            | sym::INFRA_LUMINOSITY
            | sym::INVISIBILITY
            | sym::LAYER
            | sym::LUMINOSITY
            | sym::MAPTEXT
            | sym::MAPTEXT_HEIGHT
            | sym::MAPTEXT_WIDTH
            | sym::MAPTEXT_X
            | sym::MAPTEXT_Y
            | sym::MOUSE_DROP_ZONE
            | sym::MOUSE_OPACITY
            | sym::NAME
            | sym::OPACITY
            | sym::OVERRIDE
            | sym::PLANE
            | sym::RENDER_SOURCE
            | sym::RENDER_TARGET
            | sym::SCREEN_LOC
            | sym::SEE_IN_DARK
            | sym::SEE_INFRARED
            | sym::SEE_INVISIBLE
            | sym::SIGHT
            | sym::STAT_NAME
            | sym::SUFFIX
            | sym::TAG
            | sym::VIS_FLAGS
    )
}

/// The cheap test for the usual writes, which every type keeps as written.
#[inline]
pub(crate) fn kept_as_written(sym: Sym, v: &Value) -> bool {
    match v {
        Value::Num(n) => {
            let max = match sym {
                sym::LAYER => return true,
                sym::DENSITY | sym::OPACITY | sym::OVERRIDE | sym::MOUSE_DROP_ZONE | sym::SEE_INFRARED => 1.0,
                sym::ANIMATE_MOVEMENT | sym::MOUSE_OPACITY => 3.0,
                sym::INVISIBILITY | sym::LUMINOSITY | sym::INFRA_LUMINOSITY => 127.0,
                sym::ALPHA | sym::BLEND_MODE | sym::SEE_INVISIBLE | sym::SEE_IN_DARK => 255.0,
                sym::APPEARANCE_FLAGS | sym::VIS_FLAGS | sym::SIGHT => 4095.0,
                sym::PLANE | sym::MAPTEXT_X | sym::MAPTEXT_Y | sym::BOUND_X | sym::BOUND_Y => 32767.0,
                _ => return false,
            };
            (0.0..=max).contains(n) && n.trunc() == *n
        }
        Value::Text(_) => keeps_any_text(sym),
        Value::Null => keeps_any_text(sym) || matches!(sym, sym::ICON | sym::SCREEN_LOC | sym::TAG),
        Value::Resource(_) | Value::Icon(_) => sym == sym::ICON,
        _ => false,
    }
}

fn keeps_any_text(sym: Sym) -> bool {
    matches!(
        sym,
        sym::NAME | sym::DESC | sym::ICON_STATE | sym::MAPTEXT | sym::RENDER_SOURCE | sym::RENDER_TARGET | sym::SUFFIX | sym::STAT_NAME
    )
}

impl Vm {
    /// The value a `converts_on_write` var holds after `v` is written to it.
    pub(crate) fn stored_value(&self, kind: Kind, type_flags: u16, sym: Sym, v: Value) -> Value {
        if !owns_builtin(kind, type_flags, sym) {
            return v;
        }
        let int = |low: i32, high: i32| (v.as_num().unwrap_or(0.0) as i32).clamp(low, high);
        let number = match sym {
            sym::LAYER => v.as_num().unwrap_or(0.0),
            sym::GLIDE_SIZE => v.as_num().unwrap_or(0.0).abs(),
            sym::DENSITY | sym::OPACITY | sym::OVERRIDE | sym::MOUSE_DROP_ZONE | sym::SEE_INFRARED => f32::from(v.truthy()),
            sym::ALPHA | sym::BLEND_MODE | sym::SEE_INVISIBLE | sym::SEE_IN_DARK => int(0, 255) as f32,
            sym::INVISIBILITY | sym::LUMINOSITY | sym::INFRA_LUMINOSITY => int(-127, 127) as f32,
            sym::PLANE => f32::from(int(i32::MIN, i32::MAX) as i16),
            sym::APPEARANCE_FLAGS => (int(0, 0xFFFF) & 0xFFF) as f32,
            sym::VIS_FLAGS | sym::SIGHT => int(0, 0xFFFF) as f32,
            sym::MOUSE_OPACITY => (int(-127, 127) & 3) as f32,
            sym::ANIMATE_MOVEMENT => (int(0, i32::MAX) & 3) as f32,
            sym::MAPTEXT_X | sym::MAPTEXT_Y | sym::BOUND_X | sym::BOUND_Y => int(-32767, 32767) as f32,
            sym::BOUND_WIDTH | sym::BOUND_HEIGHT => f32::from(int(1, 0xFFFF) as i16),
            sym::MAPTEXT_WIDTH | sym::MAPTEXT_HEIGHT => match int(0, 0xFFFF) {
                0 if type_flags & tflags::MUTABLE_APPEARANCE == 0 => {
                    let (width, height) = self.world_icon_size();
                    f32::from(if sym == sym::MAPTEXT_WIDTH { width } else { height })
                }
                size => size as f32,
            },
            sym::ICON => return match v {
                Value::Resource(_) | Value::Icon(_) | Value::External(_) => v,
                Value::Ref(_) if self.is_icon_obj(&v).is_some() => v,
                _ => Value::Null,
            },
            _ => return match v {
                Value::Text(ref text) if text.is_empty() && (sym == sym::TAG || sym == sym::SCREEN_LOC && type_flags & tflags::MUTABLE_APPEARANCE == 0) => Value::Null,
                Value::Text(_) => v,
                _ => Value::Null,
            },
        };
        Value::Num(number)
    }
}

/// Other types may declare ordinary vars with these names.
fn owns_builtin(kind: Kind, type_flags: u16, sym: Sym) -> bool {
    let image = kind != Kind::Appearance && type_flags & tflags::IMAGE != 0;
    match sym {
        sym::SIGHT | sym::SEE_INVISIBLE | sym::SEE_IN_DARK | sym::SEE_INFRARED => kind == Kind::Mob,
        sym::BOUND_X | sym::BOUND_Y | sym::BOUND_WIDTH | sym::BOUND_HEIGHT => kind.is_movable(),
        sym::ANIMATE_MOVEMENT | sym::GLIDE_SIZE | sym::SCREEN_LOC => kind.is_movable() || image,
        sym::VIS_FLAGS => kind.is_atom() && kind != Kind::Area || image && type_flags & tflags::MUTABLE_APPEARANCE != 0,
        sym::OVERRIDE => image,
        sym::TAG => kind != Kind::Appearance,
        _ => kind.is_atom() || image,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_edits_and_type_defaults_hold_the_converted_value() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("stored.dme");
        let map = dir.path().join("stored.dmm");
        std::fs::write(&map, concat!(
            "\"a\" = (/obj/edited{alpha = 300; density = 5; name = 5; layer = \"a\"; plane = 1.9; pixel_x = 1.5; level = 1.5},",
            "/turf,/area)\n(1,1,1) = {\"\na\n\"}\n",
        )).unwrap();
        std::fs::write(&dme, r#"
/obj/edited
    invisibility = 50.5
    var/level = 0
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[map]).unwrap();
        let ty = vm.find_type("/obj/edited").unwrap();
        let id = (0..vm.objs.len() as u32).map(ObjId).find(|id| vm.obj(*id).is_some_and(|o| o.ty == ty)).unwrap();
        let object = Value::Ref(id);
        for (name, expected) in [
            ("alpha", 255.0), ("density", 1.0), ("layer", 0.0), ("plane", 1.0), ("invisibility", 50.0), ("pixel_x", 1.5), ("level", 1.5),
        ] {
            assert_eq!(vm.get_var(&object, name).unwrap().as_num(), Some(expected), "{name}");
        }
        assert!(matches!(vm.get_var(&object, "name").unwrap(), Value::Null));
    }

    #[test]
    fn values_kept_as_written_need_no_conversion() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("kept.dme");
        std::fs::write(&dme, "/world/New()\n\treturn\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        let syms = (0..u16::MAX as u32).map(Sym).filter(|sym| converts_on_write(*sym));
        for sym in syms {
            for (kind, flags) in [(Kind::Mob, 0), (Kind::Datum, tflags::IMAGE), (Kind::Datum, tflags::IMAGE | tflags::MUTABLE_APPEARANCE)] {
                for n in (-3..70_000).map(|n| n as f32 / 2.0).chain([65_535.0, 65_536.0, 1e9]).filter(|n| kept_as_written(sym, &Value::Num(*n))) {
                    assert_eq!(vm.stored_value(kind, flags, sym, Value::Num(n)).as_num(), Some(n), "{sym:?} {n}");
                }
                if kept_as_written(sym, &Value::Null) {
                    assert!(matches!(vm.stored_value(kind, flags, sym, Value::Null), Value::Null), "{sym:?}");
                }
                if kept_as_written(sym, &Value::str("")) {
                    assert!(matches!(vm.stored_value(kind, flags, sym, Value::str("")), Value::Text(_)), "{sym:?}");
                }
            }
        }
    }

    #[test]
    fn only_owners_of_a_built_in_var_convert_it() {
        let (mob, obj) = (Kind::Mob, Kind::Obj);
        assert!(owns_builtin(mob, 0, sym::SIGHT) && !owns_builtin(obj, 0, sym::SIGHT));
        assert!(owns_builtin(obj, 0, sym::BOUND_X) && !owns_builtin(Kind::Turf, 0, sym::BOUND_X));
        assert!(!owns_builtin(Kind::Datum, 0, sym::ALPHA) && owns_builtin(Kind::Datum, tflags::IMAGE, sym::ALPHA));
        assert!(owns_builtin(Kind::Datum, 0, sym::TAG));
        assert!(!owns_builtin(Kind::Appearance, tflags::IMAGE, sym::ALPHA));
    }
}
