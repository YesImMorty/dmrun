use super::*;

/// Whether BYOND keeps a converted form of what DM code writes to this var.
/// Fractions in `pixel_*` and `step_*` stay as written, clients may use them;
/// non-numeric values and out-of-range offsets are still converted/clamped.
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
            | sym::MOUSE_DRAG_POINTER
            | sym::MOUSE_DROP_POINTER
            | sym::MOUSE_DROP_ZONE
            | sym::MOUSE_OPACITY
            | sym::MOUSE_OVER_POINTER
            | sym::NAME
            | sym::OPACITY
            | sym::OVERRIDE
            | sym::PIXEL_W
            | sym::PIXEL_X
            | sym::PIXEL_Y
            | sym::PIXEL_Z
            | sym::PLANE
            | sym::RENDER_SOURCE
            | sym::RENDER_TARGET
            | sym::SCREEN_LOC
            | sym::SEE_IN_DARK
            | sym::SEE_INFRARED
            | sym::SEE_INVISIBLE
            | sym::SIGHT
            | sym::STAT_NAME
            | sym::STEP_SIZE_PROC
            | sym::STEP_X
            | sym::STEP_Y
            | sym::SUFFIX
            | sym::TAG
            | sym::VIS_FLAGS
    )
}

/// Compile-time `dir` default on atoms and `/image` types: only the 8 valid
/// compass directions survive truncation; anything else defaults to `SOUTH` (`2`).
#[inline]
pub(crate) fn compile_time_dir(v: &Value) -> Value {
    let d = v.as_num().unwrap_or(0.0) as i32;
    let valid = matches!(d, 1 | 2 | 4 | 5 | 6 | 8 | 9 | 10);
    Value::Num(if valid { d as f32 } else { 2.0 })
}

/// The cheap test for the usual writes, which every type keeps as written.
#[inline]
pub(crate) fn kept_as_written(sym: Sym, v: &Value) -> bool {
    match v {
        Value::Num(n) => {
            // Canonicalize -0.0 to +0.0 (matching AppearanceKey bit equality).
            let non_neg_zero = *n != 0.0 || n.is_sign_positive();
            match sym {
                sym::LAYER | sym::STEP_X | sym::STEP_Y => n.is_finite() && non_neg_zero,
                sym::GLIDE_SIZE => n.is_finite() && n.is_sign_positive(),
                sym::STEP_SIZE_PROC => n.is_finite() && *n >= 1.0 / 1024.0,
                sym::PIXEL_X | sym::PIXEL_Y | sym::PIXEL_W | sym::PIXEL_Z => {
                    (-32767.0..=32767.0).contains(n) && non_neg_zero
                }
                sym::INVISIBILITY | sym::LUMINOSITY | sym::INFRA_LUMINOSITY => {
                    (-127.0..=127.0).contains(n) && non_neg_zero && n.trunc() == *n
                }
                sym::PLANE | sym::MAPTEXT_X | sym::MAPTEXT_Y | sym::BOUND_X | sym::BOUND_Y => {
                    (-32767.0..=32767.0).contains(n) && non_neg_zero && n.trunc() == *n
                }
                sym::BOUND_WIDTH | sym::BOUND_HEIGHT => {
                    (1.0..=32767.0).contains(n) && n.trunc() == *n
                }
                // `0` is stored internally but reads back as `world.icon_size` on
                // non-`/mutable_appearance` atoms/images, so exclude `0` here.
                sym::MAPTEXT_WIDTH | sym::MAPTEXT_HEIGHT => {
                    (1.0..=65535.0).contains(n) && n.trunc() == *n
                }
                sym::MOUSE_DRAG_POINTER | sym::MOUSE_DROP_POINTER | sym::MOUSE_OVER_POINTER => {
                    n.is_sign_positive() && *n <= 7.0 && n.trunc() == *n
                }
                _ => {
                    let max = match sym {
                        sym::DENSITY | sym::OPACITY | sym::OVERRIDE | sym::MOUSE_DROP_ZONE | sym::SEE_INFRARED => 1.0,
                        sym::ANIMATE_MOVEMENT | sym::MOUSE_OPACITY => 3.0,
                        sym::ALPHA | sym::BLEND_MODE | sym::SEE_INVISIBLE | sym::SEE_IN_DARK => 255.0,
                        sym::APPEARANCE_FLAGS => 4095.0,
                        sym::VIS_FLAGS | sym::SIGHT => 65535.0,
                        _ => return false,
                    };
                    n.is_sign_positive() && *n <= max && n.trunc() == *n
                }
            }
        }
        Value::Text(t) => {
            keeps_any_text(sym)
                || matches!(sym, sym::MOUSE_DRAG_POINTER | sym::MOUSE_DROP_POINTER | sym::MOUSE_OVER_POINTER)
                || (matches!(sym, sym::SCREEN_LOC | sym::TAG) && !t.is_empty())
        }
        Value::Null => {
            keeps_any_text(sym)
                || matches!(
                    sym,
                    sym::ICON
                        | sym::SCREEN_LOC
                        | sym::TAG
                        | sym::MOUSE_DRAG_POINTER
                        | sym::MOUSE_DROP_POINTER
                        | sym::MOUSE_OVER_POINTER
                )
        }
        Value::Resource(_) | Value::Icon(_) => {
            matches!(
                sym,
                sym::ICON | sym::MOUSE_DRAG_POINTER | sym::MOUSE_DROP_POINTER | sym::MOUSE_OVER_POINTER
            )
        }
        Value::Path(_) => matches!(sym, sym::MOUSE_DRAG_POINTER | sym::MOUSE_DROP_POINTER | sym::MOUSE_OVER_POINTER),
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
            sym::LAYER | sym::STEP_X | sym::STEP_Y => {
                let n = v.as_num().unwrap_or(0.0);
                if n == 0.0 { 0.0 } else { n }
            }
            sym::GLIDE_SIZE => v.as_num().unwrap_or(0.0).abs(),
            sym::STEP_SIZE_PROC => {
                let n = v.as_num().unwrap_or(0.0).abs();
                if n < 1.0 / 1024.0 { f32::from(self.world_icon_size().0) } else { n }
            }
            sym::PIXEL_X | sym::PIXEL_Y | sym::PIXEL_W | sym::PIXEL_Z => {
                let n = v.as_num().unwrap_or(0.0);
                if n.is_nan() || n == 0.0 { 0.0 } else { n.clamp(-32767.0, 32767.0) }
            }
            sym::DENSITY | sym::OPACITY | sym::OVERRIDE | sym::MOUSE_DROP_ZONE | sym::SEE_INFRARED => f32::from(v.truthy()),
            sym::ALPHA | sym::BLEND_MODE | sym::SEE_INVISIBLE | sym::SEE_IN_DARK => int(0, 255) as f32,
            sym::INVISIBILITY | sym::LUMINOSITY | sym::INFRA_LUMINOSITY => int(-127, 127) as f32,
            sym::PLANE => {
                let n = v.as_num().unwrap_or(0.0);
                let i = if n < -2147483648.0 {
                    -2147483647_i32
                } else if n == 2147483648.0 {
                    0_i32
                } else {
                    n as i32
                };
                f32::from(i as i16)
            }
            sym::APPEARANCE_FLAGS => (int(0, 0xFFFF) & 0xFFF) as f32,
            sym::VIS_FLAGS | sym::SIGHT => int(0, 0xFFFF) as f32,
            sym::MOUSE_OPACITY => (int(-127, 127) & 3) as f32,
            sym::ANIMATE_MOVEMENT => {
                let n = v.as_num().unwrap_or(0.0);
                let u = if n == 4294967296.0 { 0 } else { n as u32 };
                (u & 3) as f32
            }
            sym::MAPTEXT_X | sym::MAPTEXT_Y | sym::BOUND_X | sym::BOUND_Y => int(-32767, 32767) as f32,
            sym::BOUND_WIDTH | sym::BOUND_HEIGHT => f32::from(int(1, 0xFFFF) as i16),
            // Store `0` internally (matching BYOND); reads on non-`/mutable_appearance`
            // atoms, images, and immutable appearances expand `0` to `world.icon_size`.
            sym::MAPTEXT_WIDTH | sym::MAPTEXT_HEIGHT => int(0, 0xFFFF) as f32,
            sym::MOUSE_DRAG_POINTER | sym::MOUSE_DROP_POINTER | sym::MOUSE_OVER_POINTER => {
                return match v {
                    Value::Num(n) if (0.0..=7.0).contains(&n) && n.trunc() == n => {
                        Value::Num(if n == 0.0 { 0.0 } else { n })
                    }
                    Value::Text(_) | Value::Resource(_) | Value::Icon(_) | Value::Path(_) => v,
                    Value::Ref(_) if self.is_icon_obj(&v).is_some() => v,
                    _ => Value::Null,
                };
            }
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
        sym::BOUND_X | sym::BOUND_Y | sym::BOUND_WIDTH | sym::BOUND_HEIGHT
            | sym::STEP_X | sym::STEP_Y | sym::STEP_SIZE_PROC => kind.is_movable(),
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
    use crate::{run_headless_case, HeadlessConfig};

    fn assert_dm_log_gc(src: &str, expected: &[&str]) {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("stored_gc.dme");
        std::fs::write(&dme, src).unwrap();
        for vm_enabled in [true, false] {
            let res = run_headless_case(
                &dme,
                &HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                },
            )
            .unwrap();
            assert_eq!(res.exit_code, 0, "vm={vm_enabled} failed");
            let expected_vec: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
            assert_eq!(res.world_log, expected_vec, "vm={vm_enabled} mismatch");
        }
    }

    #[test]
    fn map_edits_and_type_defaults_hold_the_converted_value() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("stored.dme");
        let map = dir.path().join("stored.dmm");
        std::fs::write(&map, concat!(
            "\"a\" = (/obj/edited{alpha = 300; density = 5; name = 5; layer = \"a\"; plane = 1.9; pixel_x = 1.5; pixel_y = \"a\"; pixel_w = 40000; step_x = \"a\"; step_size = 0; dir = 300; transform = list(1, 2, 3, 4, 5, 6); level = 1.5},",
            "/turf,/area)\n",
            "\"b\" = (/obj/east{dir = 0; transform = 5},/obj/east{dir = 4.9; transform = list(1, 2, 3)},/turf,/area)\n",
            "(1,1,1) = {\"\nab\n\"}\n",
        )).unwrap();
        std::fs::write(&dme, r#"
/obj/edited
    invisibility = 50.5
    var/level = 0
/obj/east
    dir = 4
/obj/bad_dir
    dir = 300
/obj/frac_dir
    dir = 4.9
/datum/bad_tag
    tag = 5
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[map]).unwrap();
        let ty = vm.find_type("/obj/edited").unwrap();
        let id = (0..vm.objs.len() as u32).map(ObjId).find(|id| vm.obj(*id).is_some_and(|o| o.ty == ty)).unwrap();
        let object = Value::Ref(id);
        for (name, expected) in [
            ("alpha", 255.0), ("density", 1.0), ("layer", 0.0), ("plane", 1.0), ("invisibility", 50.0),
            ("pixel_x", 1.5), ("pixel_y", 0.0), ("pixel_w", 32767.0), ("step_x", 0.0), ("step_size", 32.0),
            ("dir", 255.0), ("level", 1.5),
        ] {
            assert_eq!(vm.get_var(&object, name).unwrap().as_num(), Some(expected), "{name}");
        }
        assert!(matches!(vm.get_var(&object, "name").unwrap(), Value::Null));
        let xf = vm.get_var(&object, "transform").unwrap();
        assert_eq!(vm.as_matrix(&xf), Some([1.0, 2.0, 3.0, 4.0, 5.0, 6.0]));

        let ty_east = vm.find_type("/obj/east").unwrap();
        let easts: Vec<ObjId> = (0..vm.objs.len() as u32).map(ObjId).filter(|id| vm.obj(*id).is_some_and(|o| o.ty == ty_east)).collect();
        assert_eq!(easts.len(), 2);
        for eid in easts {
            assert_eq!(vm.get_var(&Value::Ref(eid), "dir").unwrap().as_num(), Some(4.0));
            assert!(matches!(vm.obj(eid).unwrap().vars.get_sym(sym::TRANSFORM), None | Some(Value::Null)));
            let xf = vm.get_var(&Value::Ref(eid), "transform").unwrap();
            assert_eq!(vm.as_matrix(&xf), Some(crate::natives::matrix::IDENTITY));
        }

        let bd = vm.instantiate(vm.find_type("/obj/bad_dir").unwrap()).unwrap();
        assert_eq!(vm.get_var(&Value::Ref(bd), "dir").unwrap().as_num(), Some(2.0));
        let fd = vm.instantiate(vm.find_type("/obj/frac_dir").unwrap()).unwrap();
        assert_eq!(vm.get_var(&Value::Ref(fd), "dir").unwrap().as_num(), Some(4.0));
        let bt = vm.instantiate(vm.find_type("/datum/bad_tag").unwrap()).unwrap();
        assert!(matches!(vm.get_var(&Value::Ref(bt), "tag").unwrap(), Value::Null));
    }

    #[test]
    fn values_kept_as_written_need_no_conversion() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("kept.dme");
        std::fs::write(&dme, "/world/New()\n\treturn\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        let syms: Vec<Sym> = (0..u16::MAX as u32).map(Sym).filter(|sym| converts_on_write(*sym)).collect();
        let sample = (-32768..=-32766)
            .chain(-129..=-126)
            .chain(-5..=5)
            .chain(126..=129)
            .chain(254..=257)
            .chain(4094..=4097)
            .chain(32766..=32769)
            .chain(65534..=65537)
            .map(|n| n as f32)
            .chain([-1.5, -0.5, -0.0, 0.0, 0.0005, 0.001, 0.5, 1.5, 1e9, -1e9, f32::INFINITY, f32::NEG_INFINITY, f32::NAN]);
        for sym in syms {
            // -0.0 must never be kept verbatim so AppearanceKey bit equality matches +0.0.
            assert!(!kept_as_written(sym, &Value::Num(-0.0)), "{sym:?} accepted -0.0");
            assert!(!kept_as_written(sym, &Value::Num(f32::NAN)), "{sym:?} accepted NaN");
            for (kind, flags) in [(Kind::Mob, 0), (Kind::Datum, tflags::IMAGE), (Kind::Datum, tflags::IMAGE | tflags::MUTABLE_APPEARANCE)] {
                for n in sample.clone().filter(|n| kept_as_written(sym, &Value::Num(*n))) {
                    let stored = vm.stored_value(kind, flags, sym, Value::Num(n)).as_num().unwrap();
                    assert_eq!(stored.to_bits(), n.to_bits(), "{sym:?} {n}");
                }
                if kept_as_written(sym, &Value::Null) {
                    assert!(matches!(vm.stored_value(kind, flags, sym, Value::Null), Value::Null), "{sym:?}");
                }
                for text in ["", "CENTER"] {
                    if kept_as_written(sym, &Value::str(text)) {
                        assert!(matches!(vm.stored_value(kind, flags, sym, Value::str(text)), Value::Text(_)), "{sym:?} {text:?}");
                    }
                }
            }
        }
        // Hot values covered by fast path.
        assert!(kept_as_written(sym::PLANE, &Value::Num(-32767.0)));
        assert!(kept_as_written(sym::MAPTEXT_X, &Value::Num(-16.0)));
        assert!(kept_as_written(sym::INVISIBILITY, &Value::Num(-50.0)));
        assert!(kept_as_written(sym::GLIDE_SIZE, &Value::Num(8.0)));
        assert!(kept_as_written(sym::MAPTEXT_WIDTH, &Value::Num(64.0)));
        assert!(!kept_as_written(sym::MAPTEXT_WIDTH, &Value::Num(0.0)));
        assert!(kept_as_written(sym::BOUND_WIDTH, &Value::Num(32.0)));
        assert!(kept_as_written(sym::SCREEN_LOC, &Value::str("CENTER")));
        assert!(!kept_as_written(sym::SCREEN_LOC, &Value::str("")));
        assert!(kept_as_written(sym::TAG, &Value::str("id")));
        assert!(!kept_as_written(sym::TAG, &Value::str("")));
        assert!(kept_as_written(sym::PIXEL_X, &Value::Num(1.5)));
        assert!(kept_as_written(sym::STEP_X, &Value::Num(-2.5)));
        assert!(kept_as_written(sym::STEP_SIZE_PROC, &Value::Num(8.0)));
    }

    #[test]
    fn only_owners_of_a_built_in_var_convert_it() {
        let (mob, obj) = (Kind::Mob, Kind::Obj);
        assert!(owns_builtin(mob, 0, sym::SIGHT) && !owns_builtin(obj, 0, sym::SIGHT));
        assert!(owns_builtin(obj, 0, sym::BOUND_X) && !owns_builtin(Kind::Turf, 0, sym::BOUND_X));
        assert!(owns_builtin(obj, 0, sym::STEP_X) && !owns_builtin(Kind::Turf, 0, sym::STEP_X));
        assert!(owns_builtin(obj, 0, sym::STEP_SIZE_PROC) && !owns_builtin(Kind::Datum, tflags::IMAGE, sym::STEP_SIZE_PROC));
        assert!(!owns_builtin(Kind::Datum, 0, sym::ALPHA) && owns_builtin(Kind::Datum, tflags::IMAGE, sym::ALPHA));
        assert!(owns_builtin(Kind::Datum, 0, sym::TAG));
        assert!(!owns_builtin(Kind::Appearance, tflags::IMAGE, sym::ALPHA));
    }

    #[test]
    fn transform_and_pixel_step_reject_invalid_refs_with_gc_verify() {
        let src = r#"
/world
	icon_size = "48x40"
/datum/probe
	var/label
/datum/probe/New(l)
	label = l
/datum/probe/Del()
	world.log << "DEL:[label]"
/proc/make_bad()
	return new /datum/probe("dyn_bad")
/proc/make_good()
	return list(1, 2, 3, 4, 5, 6)
/obj/dyn_bad_xform
	name = "obj"
	transform = make_bad()
/obj/dyn_good_xform
	transform = make_good()
/obj/good_xform
	transform = list(1, 2, 3, 4, 5, 6)
/obj/bad_scalar_xform
	name = "obj"
	transform = 5
/world/New()
	var/obj/O = new
	var/datum/probe/P1 = new("xform_datum")
	O.transform = P1
	P1 = null
	var/datum/probe/P2 = new("px_datum")
	O.pixel_x = P2
	P2 = null
	var/datum/probe/P3 = new("sx_datum")
	O.step_x = P3
	P3 = null
	var/datum/probe/P4 = new("ss_datum")
	O.step_size = P4
	P4 = null
	O.transform = list(1, 2, 3)
	O.transform = alist("a" = 1, "b" = 2, "c" = 3, "d" = 4, "e" = 5, "f" = 6)
	var/obj/O2 = new
	var/obj/DB = new /obj/dyn_bad_xform
	var/obj/BS = new /obj/bad_scalar_xform
	var/obj/DG = new /obj/dyn_good_xform
	var/matrix/MDG = DG.transform
	var/obj/H = new
	H.overlays = list(/obj/good_xform)
	var/image/IG = image(/obj/good_xform)
	var/matrix/MOV = H.overlays[1]:transform
	var/matrix/MIG = IG.transform
	world.log << "eq:[O.appearance == O2.appearance],[DB.appearance == O2.appearance],[BS.appearance == O2.appearance]"
	world.log << "mats:[MDG.a],[MDG.f]|[MOV.a],[MOV.f]|[MIG.a],[MIG.f]"
	world.log << "ps:[O.pixel_x],[O.step_x],[O.step_size]"
	// Fractional pixel_x stays fractional while out-of-range clamps.
	O.pixel_x = 1.5
	O.pixel_y = 40000
	O.pixel_w = -40000
	O.pixel_z = (1e40 - 1e40)
	world.log << "px_frac:[O.pixel_x],[O.pixel_y],[O.pixel_w],[O.pixel_z]"
	del world
"#;
        assert_dm_log_gc(
            src,
            &[
                "DEL:xform_datum",
                "DEL:px_datum",
                "DEL:sx_datum",
                "DEL:ss_datum",
                "DEL:dyn_bad",
                "eq:1,1,1",
                "mats:1,6|1,6|1,6",
                "ps:0,0,48",
                "px_frac:1.5,32767,-32767,0",
            ],
        );
    }

    #[test]
    fn plane_and_animate_movement_overflow_and_maptext_zero_copies() {
        let src = r#"
/world
	icon_size = "48x40"
/world/New()
	var/obj/O = new
	var/inf = 1e40
	var/ninf = -1e40
	var/list/planes = list()
	for(var/v in list(ninf, -5e9, -2147483904, -2147483648, -2147483520, 2147483520, 2147483648, 2147483904, 5e9, inf))
		O.plane = v
		planes += "[O.plane]"
	world.log << "planes:[jointext(planes, ",")]"
	var/list/ams = list()
	for(var/v in list(ninf, -1, 0, 3, 4, 2147483648, 3000000000, 4294967040, 4294967296, 4294967808, 5e9, inf))
		O.animate_movement = v
		ams += "[O.animate_movement]"
	world.log << "ams:[jointext(ams, ",")]"
	// maptext_width/height = 0 across all appearance copy directions
	var/obj/MO = new
	MO.maptext_width = 0
	MO.maptext_height = 0
	var/mutable_appearance/MA_from_0 = new(MO)
	var/obj/MO48 = new
	MO48.maptext_width = 48
	MO48.maptext_height = 40
	var/mutable_appearance/MA_from_48 = new(MO48)
	var/mutable_appearance/MMA = new
	MMA.maptext_width = 0
	MMA.maptext_height = 0
	var/image/I_from_MA = image(MMA)
	var/image/NI_from_MA = new /image(MMA)
	var/obj/MO3 = new
	MO3.appearance = MMA
	world.log << "mt:[MO.maptext_width],[MO.maptext_height]|[MO.appearance:maptext_width],[MO.appearance:maptext_height]|[MA_from_0.maptext_width],[MA_from_0.maptext_height]|[MA_from_48.maptext_width],[MA_from_48.maptext_height]|[I_from_MA.maptext_width],[I_from_MA.maptext_height]|[NI_from_MA.maptext_width],[NI_from_MA.maptext_height]|[MO3.maptext_width],[MO3.maptext_height]|eq=[MO.appearance == MO48.appearance]"
	del world
"#;
        assert_dm_log_gc(
            src,
            &[
                "planes:1,1,1,0,128,-128,0,-1,-1,-1",
                "ams:0,0,0,3,0,0,0,0,0,3,3,3",
                "mt:48,40|48,40|0,0|48,40|48,40|48,40|48,40|eq=0",
            ],
        );
    }
}
