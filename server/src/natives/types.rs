use crate::interp::*;
use crate::value::*;
use super::util::{arg, num};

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
                        Value::ProcRef(pr) => {
                            if let Some(t) = pr.ty.filter(|_| pr.name.is_empty()) {
                                // Procs this type declares (`proc/x`), not overrides.
                                for (pname, p) in self.ty(t).procs.iter() {
                                    if p.declaration.is_some() {
                                        out.push(Value::proc_ref(Some(t), pname.as_str(), false));
                                    }
                                }
                            }
                        }
                        Value::Path(p) => {
                            out.extend(self.subtypes_of(*p).iter().map(|t| Value::Path(*t)));
                        }
                        Value::Text(_) => {
                            let raw = self.flat(v);
                            let s = raw.as_ref();
                            if let Some(p) = self.find_type(s).filter(|t| t.index() != 0) {
                                out.extend(self.subtypes_of(p).iter().map(|t| Value::Path(*t)));
                            } else if let Some(owner) = s.strip_suffix("/proc").or_else(|| s.strip_suffix("/verb")) {
                                if let Some(t) = self.find_type(owner).filter(|t| t.index() != 0) {
                                    for (pname, p) in self.ty(t).procs.iter() {
                                        if p.declaration.is_some() {
                                            out.push(Value::proc_ref(Some(t), pname.as_str(), false));
                                        }
                                    }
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
}
