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
                    if let Value::ProcRef(pr) = v {
                        if let Some(t) = pr.ty.filter(|_| pr.name.is_empty()) {
                            // Procs this type declares (`proc/x`), not overrides.
                            for (pname, p) in self.ty(t).procs.iter() {
                                if p.declaration.is_some() {
                                    out.push(Value::proc_ref(Some(t), pname.as_str(), false));
                                }
                            }
                        }
                    }
                    if let Value::Path(p) = v {
                        out.extend(self.subtypes_of(*p).iter().map(|t| Value::Path(*t)));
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
