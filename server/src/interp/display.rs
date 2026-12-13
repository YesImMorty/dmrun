use super::*;

thread_local! {
    static EMPTY_RC: Rc<str> = Rc::from("");
    static GENDER_NEUTER: Rc<str> = Rc::from("neuter");
    static GENDER_MALE: Rc<str> = Rc::from("male");
    static GENDER_FEMALE: Rc<str> = Rc::from("female");
    static GENDER_PLURAL: Rc<str> = Rc::from("plural");
}

#[inline]
fn intern_gender_rc(t: &Text) -> Rc<str> {
    match t.as_str() {
        "neuter" => GENDER_NEUTER.with(Rc::clone),
        "male" => GENDER_MALE.with(Rc::clone),
        "female" => GENDER_FEMALE.with(Rc::clone),
        "plural" => GENDER_PLURAL.with(Rc::clone),
        _ => t.flat(),
    }
}

impl Vm {
    pub fn snapshot(&self, id: ObjId) -> Option<AtomSnap> {
        let o = self.obj(id)?;
        let name = match o.vars.get_sym(sym::NAME) {
            Some(Value::Text(t)) => t.flat(),
            _ => EMPTY_RC.with(Rc::clone),
        };
        let gender = match o.vars.get_sym(sym::GENDER) {
            Some(Value::Text(t)) => intern_gender_rc(t),
            _ => GENDER_NEUTER.with(Rc::clone),
        };
        Some(AtomSnap {
            type_path: self.type_path(o.ty),
            name,
            initial_name: o.initial_name.flat(),
            gender,
            id,
        })
    }

    pub(crate) fn inline_icon(&mut self, value: &Value) -> Text {
        if self.headless {
            // Preserve the stock DM image tag in diagnostic and differential runs.
            let mut state = String::new();
            let resource = match self.inline_icon_appearance(value) {
                Some((name, _)) => {
                    state = name;
                    match value {
                        Value::Resource(_) => value.clone(),
                        Value::Ref(id) | Value::Icon(id) => self.icon_resource(*id),
                        _ => Value::Null,
                    }
                }
                None => Value::Null,
            };
            let reference = self.value_ref_string(&resource);
            let state = if state.is_empty() { String::new() } else { format!(" ICONSTATE='{state}'") };
            return Text::plain(&format!("<IMG CLASS=icon SRC={reference}{state}>"));
        }
        self.inline_icon_frame(value).map_or_else(|| Text::plain(""), |path| {
            Text::plain(&format!(r#"<img class="icon dmrun-inline-icon" src="/rsc/{path}" alt="">"#))
        })
    }

    pub fn to_arg(&self, v: &Value) -> Arg {
        match v {
            Value::LazyEmptyList => unreachable!("unmaterialized instance field"),
            Value::EmptyListInitializer(_) => Arg::Datum("".into(), self.value_ref_string(v).into()),
            Value::Pointer(_) => Arg::Datum("/pointer".into(), REF_NULL.into()),
            Value::Null => Arg::Datum("".into(), REF_NULL.into()),
            Value::Num(n) => Arg::Num(*n),
            Value::Text(t) => Arg::Text(t.clone()),
            Value::DeletedSrc(id) => Arg::Datum("".into(), ref_string(*id).into()),
            Value::Ref(id) => match self.obj(*id) {
                Some(o) if o.kind.is_atom() => Arg::Atom(Box::new(self.snapshot(*id).unwrap())),
                Some(o) if o.kind == Kind::Client => Arg::Datum(
                    match o.vars.get_sym(sym::KEY) {
                        Some(Value::Text(t)) => t.flat(),
                        _ => "client".into(),
                    },
                    ref_string(*id).into(),
                ),
                Some(_) if self.is_pixloc(v) => Arg::Datum(self.pixloc_text(*id).into(), ref_string(*id).into()),
                // An exception shows as its name.
                Some(o) if self.has_type_flag(o.ty, tflags::EXCEPTION) => {
                    let shown = match o.vars.get_sym(sym::NAME) {
                        Some(Value::Text(t)) => t.flat(),
                        Some(other) => self.flat(other),
                        None => "".into(),
                    };
                    Arg::Datum(shown, ref_string(*id).into())
                }
                Some(_) if self.is_generator(v) => Arg::Datum(self.generator_text(*id).unwrap_or_default().into(), ref_string(*id).into()),
                Some(_) if self.is_vector(v) => {
                    let (c, len) = self.vector_parts(*id);
                    let parts: Vec<String> = c[..len.clamp(2, 3)].iter().map(|n| text::fmt_num(*n)).collect();
                    Arg::Datum(format!("vector({})", parts.join(",")).into(), ref_string(*id).into())
                }
                Some(o) => Arg::Datum(self.type_path(o.ty).into(), ref_string(*id).into()),
                None => Arg::Datum("".into(), ref_string(*id).into()),
            },
            Value::List(l) => Arg::Datum("/list".into(), self.list_ref_string(l).into()),
            Value::Path(p) => Arg::Datum(self.type_path(*p).into(), path_ref_string(*p).into()),
            Value::Resource(r) => Arg::Datum(r.as_ref().into(), self.file_ref_string(r).into()),
            Value::Icon(id) => Arg::Datum("icon".into(), icon_ref_string(*id).into()),
            Value::WorldLog | Value::Global | Value::External(_) => Arg::Datum("".into(), REF_NULL.into()),
            Value::ProcRef(pr) => Arg::Datum(
                self.to_text(v).flat(),
                self.proc_ref_string(pr).into(),
            ),
        }
    }

    /// Text value of anything, for `+` concatenation and natives.
    pub fn to_text(&self, v: &Value) -> Text {
        match v {
            Value::LazyEmptyList => unreachable!("unmaterialized instance field"),
            Value::Text(t) => t.clone(),
            Value::Num(n) => Text::plain(&text::fmt_num(*n)),
            Value::Null | Value::DeletedSrc(_) | Value::WorldLog | Value::Global | Value::External(_) | Value::Pointer(_) | Value::EmptyListInitializer(_) => Text::plain(""),
            Value::Ref(id) => match self.obj(*id) {
                Some(o) if o.kind.is_atom() => {
                    let Some(Value::Text(t)) = o.vars.get_sym(sym::NAME) else {
                        return Text::plain("");
                    };
                    Text::plain(&text::classify_name(&t.flat()).1)
                }
                Some(o) if o.kind == Kind::Client => {
                    let s = match o.vars.get_sym(sym::KEY) {
                        Some(Value::Text(t)) => t.flat(),
                        _ => return Text::plain("client"),
                    };
                    Text::plain(&s)
                }
                Some(_) if self.is_pixloc(v) => Text::plain(&self.pixloc_text(*id)),
                Some(o) if self.has_type_flag(o.ty, tflags::EXCEPTION) => match o.vars.get_sym(sym::NAME) {
                    Some(Value::Text(t)) => t.clone(),
                    Some(other) => self.to_text(other),
                    None => Text::plain(""),
                },
                Some(_) if self.is_generator(v) => Text::plain(&self.generator_text(*id).unwrap_or_default()),
                Some(_) if self.is_vector(v) => {
                    let (c, len) = self.vector_parts(*id);
                    let parts: Vec<String> = c[..len.clamp(2, 3)].iter().map(|n| text::fmt_num(*n)).collect();
                    Text::plain(&format!("vector({})", parts.join(",")))
                }
                Some(o) => Text::plain(self.type_path(o.ty)),
                None => Text::plain(""),
            },
            Value::List(_) => Text::plain("/list"),
            Value::Path(p) => Text::plain(self.type_path(*p)),
            Value::Resource(r) => Text::plain(r.as_ref()),
            Value::Icon(_) => Text::plain("icon"),
            Value::ProcRef(pr) => Text::plain(&match pr.ty {
                Some(t) => {
                    let verb = self.ty(t).procs.get(&pr.name).and_then(|p| p.declaration.as_deref())
                        .is_some_and(|d| d.kind == dm::ast::ProcDeclKind::Verb);
                    format!("{}/{}/{}", self.type_path(t), if verb { "verb" } else { "proc" }, pr.name)
                }
                None => format!("/proc/{}", pr.name),
            }),
        }
    }

    pub fn flat(&self, v: &Value) -> Rc<str> {
        self.to_text(v).flat()
    }

}
