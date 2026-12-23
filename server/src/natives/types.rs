use crate::interp::*;
use crate::value::*;
use super::util::{arg, num};
use dm::ast::ProcDeclKind;
use dm::objtree::NodeIndex;

impl Vm {

    pub(crate) fn global_predicates(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "istext" => Value::bool(matches!(arg(&a, 0), Value::Text(_))),
            "isnum" => Value::bool(matches!(arg(&a, 0), Value::Num(_))),
            "isnan" => Value::bool(num(&a, 0, 0.0).is_nan()),
            "isnull" => Value::bool(matches!(arg(&a, 0), Value::Null)),
            "islist" => Value::bool(matches!(arg(&a, 0), Value::List(_))),
            "isicon" => Value::bool(matches!(arg(&a, 0), Value::Resource(_) | Value::Icon(_)) || self.is_icon_obj(&arg(&a, 0)).is_some()),
            "ispath" => match (arg(&a, 0), arg(&a, 1)) {
                (Value::Path(p), Value::Path(t)) => Value::bool(self.is_subtype(p, t)),
                (Value::Path(_), Value::Null) => Value::bool(true),
                _ => Value::bool(false),
            },
            "istype" => match arg(&a, 1) {
                Value::Path(t) => Value::bool(self.istype(&arg(&a, 0), t)),
                // istype(x, some_object): against that object's type.
                Value::Ref(r) => match self.obj(r).map(|o| o.ty) {
                    Some(t) => Value::bool(self.istype(&arg(&a, 0), t)),
                    None => Value::bool(false),
                },
                _ => Value::bool(false),
            },
            "ismob" | "isobj" | "isturf" | "isarea" | "isloc" => {
                let k = self.kind(&arg(&a, 0));
                Value::bool(match name {
                    "ismob" => k == Some(Kind::Mob),
                    "isobj" => matches!(k, Some(Kind::Obj | Kind::Movable)),
                    "isturf" => k == Some(Kind::Turf),
                    "isarea" => k == Some(Kind::Area),
                    _ => arg(&a, 0).as_ref().is_some_and(|id| self.is_subtype_path(id, "/atom")),
                })
            }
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
                        Value::Path(p) => {
                            out.extend(self.subtypes_of(*p).iter().map(|t| Value::Path(*t)));
                        }
                        Value::Text(_) => {
                            let raw = self.flat(v);
                            let s = raw.as_ref();
                            if let Some(p) = self.find_type(s).filter(|t| t.index() != 0) {
                                out.extend(self.subtypes_of(p).iter().map(|t| Value::Path(*t)));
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
                out.push(Value::proc_ref(ty, name.as_str(), ty.is_none()));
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
        assert!(proc_items.iter().any(|v| v.dm_eq(&Value::proc_ref(Some(living), "custom_proc", false))));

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
}
