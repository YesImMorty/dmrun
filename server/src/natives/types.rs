use crate::interp::*;
use crate::value::*;
use super::util::{arg, num};
use dm::ast::ProcDeclKind;
use dm::objtree::NodeIndex;

impl Vm {

    #[inline]
    pub(crate) fn ispath_parent(&self, p: NodeIndex, parent: &Value) -> bool {
        match parent {
            Value::Path(t) => self.is_subtype(p, *t),
            Value::Ref(r) => self.obj(*r).is_some_and(|o| {
                o.kind != Kind::World
                    && self.ty_dm_filter != Some(o.ty)
                    && self.is_subtype(p, o.ty)
            }),
            Value::List(l) => l.borrow().filters_of().is_none() && self.is_subtype(p, self.list_type(l)),
            _ => false,
        }
    }

    #[inline]
    pub(crate) fn istype_against(&self, v: &Value, target: &Value) -> bool {
        match target {
            Value::Path(t) => self.istype(v, *t),
            // istype(x, some_object): against that object's type.
            Value::Ref(r) => self.obj(*r).is_some_and(|o| self.istype(v, o.ty)),
            Value::List(l) => l.borrow().filters_of().is_none() && self.istype(v, self.list_type(l)),
            _ => false,
        }
    }

    pub(crate) fn global_predicates(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "istext" => Value::bool(matches!(arg(&a, 0), Value::Text(_))),
            "isnum" => Value::bool(matches!(arg(&a, 0), Value::Num(_))),
            "isnan" => Value::bool(num(&a, 0, 0.0).is_nan()),
            "isnull" => Value::bool(matches!(arg(&a, 0), Value::Null)),
            "islist" => Value::bool(matches!(arg(&a, 0), Value::List(_))),
            "isicon" => Value::bool(matches!(arg(&a, 0), Value::Resource(_) | Value::Icon(_)) || self.is_icon_obj(&arg(&a, 0)).is_some()),
            "ispath" => match (arg(&a, 0), arg(&a, 1)) {
                (Value::Path(_), _) if a.len() == 1 => Value::bool(true),
                (Value::Path(p), parent) => Value::bool(self.ispath_parent(p, &parent)),
                _ => Value::bool(false),
            },
            "istype" => Value::bool(self.istype_against(&arg(&a, 0), &arg(&a, 1))),
            // Every argument has to match.
            "ismob" | "isobj" | "isturf" | "isarea" | "isloc" | "ismovable" => Value::bool(!a.is_empty() && a.iter().all(|v| {
                let k = self.kind(v);
                match name {
                    "ismob" => k == Some(Kind::Mob),
                    "isobj" => matches!(k, Some(Kind::Obj | Kind::Movable)),
                    "isturf" => k == Some(Kind::Turf),
                    "isarea" => k == Some(Kind::Area),
                    "ismovable" => k.is_some_and(|k| k.is_movable()),
                    _ => k.is_some_and(|k| k.is_atom()),
                }
            })),
            _ => return Ok(None),
        }))
    }

    pub(crate) fn global_typesof(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "typesof" => {
                let mut out = Vec::new();
                for v in a {
                    match v {
                        Value::ProcRef(pr) if pr.is_group() => self.push_declared_procs(pr.ty, &pr.name, &mut out),
                        Value::Path(p) if self.has_type_flag(*p, tflags::DATUM) => {
                            out.extend(self.subtypes_of(*p).iter().map(|t| Value::Path(*t)));
                        }
                        Value::Ref(id) => {
                            if let Some(o) = self.obj(*id) {
                                if self.ty_dm_filter != Some(o.ty) && self.has_type_flag(o.ty, tflags::DATUM) {
                                    out.extend(self.subtypes_of(o.ty).iter().map(|t| Value::Path(*t)));
                                }
                            }
                        }
                        Value::Text(_) => {
                            let raw = self.flat(v);
                            let s = raw.as_ref();
                            if let Some(p) = self.find_type(s).filter(|t| t.index() != 0) {
                                if self.has_type_flag(p, tflags::DATUM) {
                                    out.extend(self.subtypes_of(p).iter().map(|t| Value::Path(*t)));
                                }
                            } else if s == "/proc" {
                                self.push_declared_procs(None, "proc", &mut out);
                            } else if let Some((owner, group @ ("proc" | "verb"))) = s.rsplit_once('/') {
                                if let Some(t) = self.find_type(owner).filter(|t| t.index() != 0) {
                                    self.push_declared_procs(Some(t), group, &mut out);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Value::list(out)
            }
            _ => return Ok(None),
        }))
    }

    /// Procs or verbs the type itself declares in the code, without overrides and built-ins.
    fn push_declared_procs(&self, ty: Option<NodeIndex>, group: &str, out: &mut Vec<Value>) {
        let kind = if group == "verb" { ProcDeclKind::Verb } else { ProcDeclKind::Proc };
        for (name, p) in self.ty(ty.unwrap_or(self.tree.root().index())).procs.iter() {
            if p.declaration.as_deref().is_some_and(|d| d.kind == kind && !d.location.is_builtins()) {
                out.push(self.declared_proc_ref(ty, name.as_str()));
            }
        }
    }

    pub(crate) fn global_refs(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "ref" => Value::str(&self.value_ref_string(&arg(&a, 0))),
            "nameof" => arg(&a, 0),
            _ => return Ok(None),
        }))
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typesof_accepts_path_and_text_paths() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("typesof.dme");
        std::fs::write(&dme, "\
/mob/living
/mob/living/carbon
/mob/living/carbon/human
/mob/living/proc/custom_proc()
    return 1
").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        let living = vm.find_type("/mob/living").unwrap();
        let carbon = vm.find_type("/mob/living/carbon").unwrap();
        let human = vm.find_type("/mob/living/carbon/human").unwrap();

        let list_items = |v: &Value| match v {
            Value::List(l) => l.borrow().items.iter().cloned().collect::<Vec<_>>(),
            other => panic!("expected Value::List, got {other:?}"),
        };

        let from_path = vm.global_typesof("typesof", &[Value::Path(living)]).unwrap().unwrap();
        let from_text = vm.global_typesof("typesof", &[Value::str("/mob/living")]).unwrap().unwrap();
        let path_items = list_items(&from_path);
        let text_items = list_items(&from_text);
        assert_eq!(path_items.len(), 3);
        assert_eq!(text_items.len(), path_items.len());
        for (a, b) in path_items.iter().zip(text_items.iter()) {
            assert!(a.dm_eq(b));
        }
        assert!(text_items.iter().any(|v| v.dm_eq(&Value::Path(living))));
        assert!(text_items.iter().any(|v| v.dm_eq(&Value::Path(carbon))));
        assert!(text_items.iter().any(|v| v.dm_eq(&Value::Path(human))));

        let procs_from_text = vm.global_typesof("typesof", &[Value::str("/mob/living/proc")]).unwrap().unwrap();
        let proc_items = list_items(&procs_from_text);
        assert!(proc_items.iter().any(|v| v.dm_eq(&vm.declared_proc_ref(Some(living), "custom_proc"))));

        for invalid in ["", "/", "/does/not/exist"] {
            let empty = vm.global_typesof("typesof", &[Value::str(invalid)]).unwrap().unwrap();
            assert!(list_items(&empty).is_empty(), "expected empty typesof for {invalid:?}");
        }
    }

    #[test]
    fn typesof_separates_procs_from_verbs_in_vm_and_ast() {
        let src = r#"
var/OUT = ""
/datum/d
    var/group = /datum/d/verb
    proc/p()
    verb/v()
    New()
        return
/datum/d/sub/p()
    return
/proc/names(list/L)
    return "[L.len]:[jointext(L, ",")]"
/world/New()
    var/datum/d/D = new
    OUT = "[names(typesof(/datum/d/proc))] [names(typesof(/datum/d/verb))] [names(typesof("/datum/d/verb"))] [names(typesof(D.group))] [names(typesof(/proc))] [D.group] [/proc]"
"#;
        let verb = "1:/datum/d/verb/v";
        let expected = format!("1:/datum/d/proc/p {verb} {verb} {verb} 1:/proc/names /datum/d/verb /proc");
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("typesof_groups.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let sym = vm.intern("OUT");
            let out = vm.get_global_sym(sym).unwrap().unwrap();
            assert_eq!(&*vm.flat(&out), expected, "vm={vm_enabled}");
        }
    }

    #[test]
    fn type_checks_test_every_argument_and_accept_instances() {
        let src = r#"
var/OUT = ""
/obj/a
/obj/a/b
/proc/append(obj/O, V)
    try
        O.contents += V
        return O.contents.len
    catch(var/exception/e)
        return e.name
/world/New()
    var/obj/a/A = new
    var/obj/a/b/B = new
    var/mob/M = new
    var/path = /obj/a
    var/n
    OUT = "[ismob(M, A)][ismob(M, M)][isobj(A, B)][isobj(A, n)][isloc(A, M)][ismovable(A, n)]"
    OUT += " [ispath(path)][ispath(path, n)][ispath(path, A)][ispath(path, B)]"
    OUT += " [jointext(typesof(A), ",")] [length(typesof(B, n, M))] [length(typesof(world))]"
    OUT += " [append(A, 5)] [append(A, B)] [append(A, list(M, null))] [A.contents.len]"
"#;
        let expected = "011010 1010 /obj/a,/obj/a/b 2 0 cannot append to list 1 cannot append to list 2";
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("type_checks.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let sym = vm.intern("OUT");
            let out = vm.get_global_sym(sym).unwrap().unwrap();
            assert_eq!(&*vm.flat(&out), expected, "vm={vm_enabled}");
        }
    }

    #[test]
    fn short_circuit_predicates_and_instance_reflection_in_vm_and_ast() {
        let src = r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1
var/OUT = ""
var/SE = 0
/obj/a
/proc/side(v)
    SE++
    return v
/proc/show(list/L)
    return "[L.len]:[jointext(L, ",")]"
/proc/check_args()
    return ispath(/list, args)
/world/New()
    var/obj/a/A = new
    var/mob/M = new
    var/turf/T = locate(1, 1, 1)
    var/area/R = T.loc
    var/obj/N = null
    var/image/IMG = image(null)
    var/image/MA = new /mutable_appearance
    var/F = filter(type="alpha")
    SE = 0
    var/r1 = ismob(A, side(M))
    var/s1 = SE
    SE = 0
    var/r2 = ismob(M, A, side(M))
    var/s2 = SE
    SE = 0
    var/r3 = ismovable(T, side(A))
    var/s3 = SE
    SE = 0
    var/r4 = ismovable(A, M, side(A))
    var/s4 = SE
    OUT = "[ismob(N, N.loc)][isobj(N, N.loc)][isturf(N, N.loc)][isarea(N, N.loc)][isloc(N, N.loc)][ismovable(N, N.loc)]"
    OUT += " [r1]/[s1],[r2]/[s2],[r3]/[s3],[r4]/[s4]"
    OUT += " [ispath(/list, list())][ispath(/alist, alist())][ispath(/list, alist())][ispath(/list, A.filters)][ispath(/list, A.contents)][check_args()]"
    OUT += " [ispath(/image, A.appearance)][ispath(/mutable_appearance, A.appearance)][ispath(/datum, A.appearance)][ispath(/dm_filter, F)][ispath(text2path("/world"), world)]"
    OUT += " [show(typesof(A.appearance))] [show(typesof(F))] [show(typesof(vector(1, 2)))] [show(typesof(pixloc(T)))] [show(typesof(new /savefile))] [show(typesof(callee))] [show(typesof(/vector))] [show(typesof(/dm_filter))]"
"#;
        let expected = "000000 0/0,0/0,0/0,1/1 110011 11000 2:/image,/mutable_appearance 0: 0: 0: 0: 0: 0: 1:/dm_filter";
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("short_circuit_types.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let sym = vm.intern("OUT");
            let out = vm.get_global_sym(sym).unwrap().unwrap();
            assert_eq!(&*vm.flat(&out), expected, "vm={vm_enabled}");
        }
    }

    #[test]
    fn contents_images_areas_xor_and_assign_in_vm_and_ast() {
        let src = r#"
/world
    maxx = 2
    maxy = 1
    maxz = 1
var/OUT = ""
var/ENTERS = 0
/obj/box
/obj/item
/area/custom
/turf/Enter(atom/movable/O)
    ENTERS++
    return 1
/proc/try_add(atom/A, V)
    try
        A.contents += V
        return "ok"
    catch(var/exception/e)
        return e.name
/proc/try_xor(atom/A, V)
    try
        A.contents ^= V
        return "ok"
    catch(var/exception/e)
        return e.name
/proc/try_eq(atom/A, V)
    try
        A.contents = V
        return "ok"
    catch(var/exception/e)
        return e.name
/world/New()
    var/obj/box/B = new
    var/obj/box/SRC = new
    var/obj/item/J = new(B)
    var/obj/item/K = new(SRC)
    var/turf/T1 = locate(1, 1, 1)
    var/area/custom/R = new
    R.contents += T1
    var/image/IMG = image(null)
    var/image/MA = new /mutable_appearance
    var/app_err = try_add(B, B.appearance)
    B.contents += IMG
    var/img_in = "[IMG.loc == B][IMG in B.contents][B.contents.len]"
    B.contents -= IMG
    var/img_out = "[isnull(IMG.loc)]"
    B.contents += MA
    var/ma_in = "[MA.loc == B]"
    B.contents -= MA
    var/ma_out = "[isnull(MA.loc)]"
    B.contents ^= list(J, J)
    var/xor_dup = "[J.loc == B]"
    var/xor_err = try_xor(B, list(5, J))
    var/xor_evict = "[isnull(J.loc)]"
    B.contents = list(J)
    var/eq_err = try_eq(B, list(5, J))
    var/eq_evict = "[isnull(J.loc)][B.contents.len]"
    B.contents = SRC
    var/eq_atom = "[K.loc == B][SRC.contents.len]"
    R.contents ^= T1
    var/turf_out = "[isnull(T1.loc)]"
    R.contents ^= T1
    var/turf_in = "[T1.loc == R]"
    var/obj/item/M = new(T1)
    ENTERS = 0
    R.contents |= M
    var/or_in = "[ENTERS]"
    ENTERS = 0
    R.contents |= list(J, J)
    var/or_out = "[ENTERS]"
    OUT = "[app_err]|[img_in]/[img_out]|[ma_in]/[ma_out]|[xor_dup]/[xor_err]/[xor_evict]|[eq_err]/[eq_evict]/[eq_atom]|[turf_out]/[turf_in]|[or_in]/[or_out]"
"#;
        let expected = "cannot append to list|111/1|1/1|1/cannot append to list/1|cannot append to list/10/10|1/1|0/2";
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("contents_parity.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let sym = vm.intern("OUT");
            let out = vm.get_global_sym(sym).unwrap().unwrap();
            assert_eq!(&*vm.flat(&out), expected, "vm={vm_enabled}");
        }
    }

    #[test]
    fn alist_identity_bounds_filters_and_vars_initial_in_vm_and_ast() {
        let src = r#"
var/OUT = ""
/obj/box
    name = "mybox"
    layer = 5
/proc/try_alist_cut(s, e)
    var/alist/A = alist("a" = 1, "b" = 2)
    try
        A.Cut(s, e)
        return "ok:[A.len]"
    catch(var/exception/ex)
        return "[ex.name]:[A.len]"
/proc/try_alist_splice(s, e)
    var/alist/A = alist("a" = 1, "b" = 2)
    try
        A.Splice(s, e)
        return "ok:[A.len]"
    catch(var/exception/ex)
        return "[ex.name]:[A.len]"
/proc/try_alist_copy(s, e)
    var/alist/A = alist("a" = 1, "b" = 2)
    try
        var/alist/R = A.Copy(s, e)
        return "ok:[R.len]:[A.len]"
    catch(var/exception/ex)
        return "[ex.name]:[A.len]"
/proc/try_filter_field(list/F, which)
    try
        switch(which)
            if("type") return "[F:type]"
            if("parent_type") return "[F:parent_type]"
            if("tag") return "[F:tag]"
    catch(var/exception/ex)
        return "err"
/world/New()
    var/obj/box/B = new
    var/list/L = list(1)
    var/alist/A = alist("a" = 1)
    var/inf = 1.#INF
    var/nan = inf - inf
    var/list/V = B.vars
    B.name = "changed"
    B.layer = 99
    var/obj/box/B2 = new
    var/list/V2 = B2.vars
    del(B2)
    OUT = "[istype(L, L)][istype(A, A)][istype(A, L)][istype(L, A)][istype(L, B.filters)][istype(B.filters, B.filters)][istype(L, B.contents)][istype(L, V)]"
    OUT += " [ispath(/list, L)][ispath(/alist, A)][ispath(/list, A)][ispath(/alist, L)][ispath(/list, B.filters)][ispath(/alist, B.filters)]"
    OUT += " [try_alist_copy(nan, 0)]|[try_alist_cut(nan, 0)]|[try_alist_splice(1, nan)]|[try_alist_cut(inf, 0)]|[try_alist_cut(-inf, 0)]|[try_alist_cut(-1, 0)]"
    OUT += " [try_filter_field(B.filters, "type")],[try_filter_field(B.filters, "parent_type")],[try_filter_field(B.filters, "tag")],[hascall(B.filters, "Add")],[isnull(locate(B.filters) in list(L, A, B.filters))]"
    OUT += " [initial(B.vars.type)],[initial(V.type)],[initial(V:name)],[initial(B.vars:layer)],[isnull(initial(B.vars:len))],[isnull(initial(V2.type))],[isnull(initial(B.filters.type))]"
"#;
        let expected = "11000011 110000 list index out of bounds:2|list index out of bounds:2|list index out of bounds:2|list index out of bounds:2|list index out of bounds:2|list index out of bounds:2 err,err,err,1,1 /obj/box,/obj/box,mybox,5,1,1,1";
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("alist_62.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let sym = vm.intern("OUT");
            let out = vm.get_global_sym(sym).unwrap().unwrap();
            assert_eq!(&*vm.flat(&out), expected, "vm={vm_enabled}");
        }
    }
}
