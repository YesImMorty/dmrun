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
        Some(AtomSnap {
            type_path: self.type_path(o.ty),
            name,
            initial_name: o.initial_name.flat(),
            gender: Self::gender_rc(o),
            id,
        })
    }

    fn gender_rc(o: &Obj) -> Rc<str> {
        match o.vars.get_sym(sym::GENDER) {
            Some(Value::Text(t)) => intern_gender_rc(t),
            _ => GENDER_NEUTER.with(Rc::clone),
        }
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
        use crate::icons::{INLINE_ICON_HEAD, INLINE_ICON_TAIL};
        self.inline_icon_frame(value).map_or_else(|| Text::plain(""), |path| {
            Text::plain(&format!("{INLINE_ICON_HEAD}{path}{INLINE_ICON_TAIL}"))
        })
    }

    /// BYOND displays a non-atom `/datum` by its `name` var when that var holds
    /// a text value, falling back to its type path otherwise.
    fn datum_display_name<'a>(&self, o: &'a Obj) -> Option<&'a Text> {
        if o.kind != Kind::Datum
            || !self.has_type_flag(o.ty, tflags::DATUM)
            || self.has_type_flag(o.ty, tflags::SAVEFILE | tflags::DM_FILTER)
        {
            return None;
        }
        match o.vars.get_sym(sym::NAME) {
            Some(Value::Text(t)) => Some(t),
            _ => None,
        }
    }

    /// `v` as an argument of `tpl`; `shown` is the text its `operator""` gave.
    pub(crate) fn interpolated_arg(&self, tpl: &Template, v: &Value, shown: Option<Text>) -> Arg {
        let arg = match shown {
            Some(text) => {
                if let Some(id) = v.as_ref() {
                    if self.obj(id).is_some_and(|o| o.kind.is_atom()) {
                        let mut snap = self.snapshot(id).unwrap();
                        snap.name = text.flat();
                        return Arg::Atom(Box::new(snap));
                    }
                }
                Arg::Text(text)
            }
            None => self.to_arg(v),
        };
        if !tpl.uses_gender() || matches!(arg, Arg::Atom(_)) {
            return arg;
        }
        let Some(o) = v.as_ref().and_then(|id| self.obj(id)) else { return arg };
        if self.has_type_flag(o.ty, tflags::IMAGE) {
            return arg;
        }
        Arg::Gendered(Box::new(GenderedArg { arg, gender: Self::gender_rc(o) }))
    }

    pub fn to_arg(&self, v: &Value) -> Arg {
        match v {
            Value::LazyEmptyList => unreachable!("unmaterialized instance field"),
            Value::EmptyListInitializer(_) => Arg::Datum("".into(), self.value_ref_string(v).into()),
            Value::Pointer(_) => Arg::Datum("/pointer".into(), REF_NULL.into()),
            Value::Null => Arg::Null(REF_NULL.into()),
            Value::Num(n) => Arg::Num(*n),
            Value::Text(t) => Arg::Text(t.clone()),
            Value::DeletedSrc(id) => Arg::Null(ref_string(*id).into()),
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
                Some(o) => match self.datum_display_name(o) {
                    Some(name) => Arg::NamedDatum(name.clone(), self.obj_ref_string(*id).into()),
                    None => Arg::Datum(self.type_path(o.ty).into(), self.obj_ref_string(*id).into()),
                },
                None => Arg::Null(ref_string(*id).into()),
            },
            Value::List(l) => Arg::Datum(l.borrow().type_path().into(), self.list_ref_string(l).into()),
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
                Some(o) => match self.datum_display_name(o) {
                    Some(name) => Text::plain(&text::classify_name(&name.flat()).1),
                    None => Text::plain(self.type_path(o.ty)),
                },
                None => Text::plain(""),
            },
            Value::List(l) => Text::plain(l.borrow().type_path()),
            Value::Path(p) => Text::plain(self.type_path(*p)),
            Value::Resource(r) => Text::plain(r.as_ref()),
            Value::Icon(_) => Text::plain("icon"),
            Value::ProcRef(pr) => Text::plain(&match pr.ty {
                Some(t) if pr.is_group() => format!("{}/{}", self.type_path(t), pr.name),
                None if pr.is_group() => format!("/{}", pr.name),
                Some(t) => {
                    let decl_slot = self.declared_proc_slot(t, &pr.name);
                    let is_override = pr.idx.is_some_and(|i| Some(i) != decl_slot)
                        || (pr.idx.is_none() && decl_slot.is_none() && self.overrides_proc(t, &pr.name));
                    let keyword = if is_override {
                        ""
                    } else if self.user_proc_decl(t, &pr.name) == Some(dm::ast::ProcDeclKind::Verb) {
                        "/verb"
                    } else {
                        "/proc"
                    };
                    format!("{}{keyword}/{}", self.type_path(t), pr.name)
                }
                None => {
                    let root = self.tree.root().index();
                    let decl_slot = pr.global.then(|| self.declared_proc_slot(root, &pr.name)).flatten();
                    let is_override = pr.global && pr.idx.is_some_and(|i| Some(i) != decl_slot);
                    if is_override {
                        format!("/{}", pr.name)
                    } else if pr.global && self.user_proc_decl(root, &pr.name) == Some(dm::ast::ProcDeclKind::Verb) {
                        format!("/verb/{}", pr.name)
                    } else {
                        format!("/proc/{}", pr.name)
                    }
                }
            }),
        }
    }

    pub fn flat(&self, v: &Value) -> Rc<str> {
        self.to_text(v).flat()
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fast::HashMap;
    use dm::objtree::ObjectTree;

    fn run_dm(source: &str) -> Vm {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = tmp.path().to_path_buf();
        let dme = dir.join("test.dme");
        std::fs::write(&dme, "#include \"main.dm\"\n").unwrap();
        std::fs::write(dir.join("main.dm"), source).unwrap();
        let ctx: &'static mut dm::Context = Box::leak(Box::default());
        let ctx: &'static dm::Context = ctx;
        let pp = dm::preprocessor::Preprocessor::new(ctx, dme).expect("pp");
        let indents = dm::indents::IndentProcessor::new(ctx, pp.collect::<Vec<_>>());
        let mut parser = dm::parser::Parser::new(ctx, indents);
        parser.enable_procs();
        let (fatal, tree) = parser.parse_object_tree_2();
        assert!(!fatal);
        let tree: &'static ObjectTree = Box::leak(Box::new(tree));
        let mut vm = Vm::new(ctx, tree, dir, HashMap::default());
        vm.boot(&[]).expect("boot");
        vm
    }

    #[test]
    fn proc_references_print_the_path_of_their_definition() {
        let mut vm = run_dm(r#"
var/global/list/OUT = list()
/datum/a/proc/f()
/datum/a/b/f()
/mob/verb/v()
/mob/kid/v()
/obj/foo/Click()
/datum/holder/var/p = /datum/a/b/f
/world/New()
    ..()
    var/datum/holder/H = new
    OUT += list(/datum/a/proc/f, /datum/a/b/f, /datum/a/b::f(), H.p, /mob/verb/v, /mob/kid/v, /obj/foo/Click)
"#);
        let out = vm.get_global("OUT").unwrap().unwrap();
        let printed: Vec<_> = (1..=7)
            .map(|i| { let v = vm.index_value(&out, &Value::Num(i as f32)).unwrap(); vm.flat(&v).to_string() })
            .collect();
        assert_eq!(printed, ["/datum/a/proc/f", "/datum/a/b/f", "/datum/a/b/f", "/datum/a/b/f", "/mob/verb/v", "/mob/kid/v", "/obj/foo/Click"]);
    }

    #[test]
    fn named_datum_stringification_matches_byond() {
        let mut vm = run_dm(r#"
var/global/list/OUT = list()

/datum/antag
    var/name = "\improper Ash Walker"

/datum/carrier
    var/name = "modular laser"

/datum/reagent_sample
    var/name = "Water"

/datum/proper_low
    var/name = "\proper widget"

/datum/empty_name
    var/name = ""

/datum/null_name
    var/name = null

/datum/num_name
    var/name = 42

/datum/plain

/datum/custom_op
    var/name = "ignored"
/datum/custom_op/proc/operator""()
    return "custom-op"

/obj/box_atom
    name = "box"

/world/New()
    ..()
    var/datum/antag/A = new
    var/datum/carrier/C = new
    var/datum/reagent_sample/R = new
    var/datum/proper_low/P = new
    var/datum/empty_name/E = new
    var/datum/null_name/N = new
    var/datum/num_name/M = new
    var/datum/plain/PL = new
    var/datum/custom_op/OP = new
    var/obj/box_atom/B = new
    var/exception/EX = new("boom")
    var/image/IM_NULL = new
    var/image/IM_NAMED = image(B)
    var/F = filter(type = "blur", name = "myblur")
    var/savefile/SF = new("test.sav")

    OUT["antag_bare"] = "[A]"
    OUT["antag_the"] = "You are \the [A]."
    OUT["antag_The"] = "\The [A]"
    OUT["antag_a"] = "\a [A]"
    OUT["antag_A"] = "\A [A]"
    OUT["antag_ref"] = (locate("\ref[A]") == A)
    OUT["antag_concat"] = jointext(list(A), "")
    OUT["antag_join"] = jointext(list(A, C, R), ",")
    OUT["antag_json"] = json_encode(list(A, C, PL))

    OUT["carrier_bare"] = "[C]"
    OUT["carrier_mid"] = "see [C]"
    OUT["carrier_the"] = "\the [C]"
    OUT["carrier_a"] = "\a [C]"
    C.name = "updated laser"
    OUT["carrier_mut"] = "[C]"
    OUT["carrier_list_join"] = list(A, C, PL).Join("|")

    OUT["reagent_bare"] = "[R]"
    OUT["reagent_the"] = "\the [R]"
    OUT["proper_bare"] = "[P]"
    OUT["proper_the"] = "\the [P]"
    OUT["empty_bare"] = "[E]"

    OUT["null_bare"] = "[N]"
    OUT["null_the"] = "\the [N]"
    OUT["num_bare"] = "[M]"
    OUT["plain_bare"] = "[PL]"
    OUT["plain_the"] = "\the [PL]"
    OUT["plain_concat"] = jointext(list(PL), "")
    OUT["op_bare"] = "[OP]"

    OUT["atom_bare"] = "[B]"
    OUT["atom_mid"] = "see [B]"
    OUT["exc_bare"] = "[EX]"
    OUT["img_null"] = "[IM_NULL]"
    OUT["img_named"] = "[IM_NAMED]"
    OUT["filter_bare"] = "[F]"
    OUT["savefile_bare"] = "[SF]"
    OUT["savefile_concat"] = jointext(list(SF), "")
"#);
        let out = vm.get_global("OUT").unwrap().unwrap();
        let mut get = |key: &str| -> String {
            let v = vm.index_value(&out, &Value::str(key)).unwrap();
            vm.flat(&v).to_string()
        };

        assert_eq!(get("antag_bare"), "Ash Walker");
        assert_eq!(get("antag_the"), "You are the Ash Walker.");
        assert_eq!(get("antag_The"), "The Ash Walker");
        assert_eq!(get("antag_a"), "an Ash Walker");
        assert_eq!(get("antag_A"), "An Ash Walker");
        assert_eq!(get("antag_ref"), "1");
        assert_eq!(get("antag_concat"), "Ash Walker");
        assert_eq!(get("antag_join"), "Ash Walker,modular laser,Water");
        assert_eq!(get("antag_json"), r#"["Ash Walker","modular laser","/datum/plain"]"#);

        assert_eq!(get("carrier_bare"), "modular laser");
        assert_eq!(get("carrier_mid"), "see modular laser");
        assert_eq!(get("carrier_the"), "the modular laser");
        assert_eq!(get("carrier_a"), "a modular laser");
        assert_eq!(get("carrier_mut"), "updated laser");
        assert_eq!(get("carrier_list_join"), "Ash Walker|updated laser|/datum/plain");

        assert_eq!(get("reagent_bare"), "Water");
        assert_eq!(get("reagent_the"), "Water");
        assert_eq!(get("proper_bare"), "widget");
        assert_eq!(get("proper_the"), "widget");
        assert_eq!(get("empty_bare"), "");

        assert_eq!(get("null_bare"), "/datum/null_name");
        assert_eq!(get("null_the"), "/datum/null_name");
        assert_eq!(get("num_bare"), "/datum/num_name");
        assert_eq!(get("plain_bare"), "/datum/plain");
        assert_eq!(get("plain_the"), "/datum/plain");
        assert_eq!(get("plain_concat"), "/datum/plain");
        assert_eq!(get("op_bare"), "custom-op");

        assert_eq!(get("atom_bare"), "The box");
        assert_eq!(get("atom_mid"), "see the box");
        assert_eq!(get("exc_bare"), "boom");
        assert_eq!(get("img_null"), "/image");
        assert_eq!(get("img_named"), "box");
        assert_eq!(get("filter_bare"), "/dm_filter");
        assert_eq!(get("savefile_bare"), "/savefile");
        assert_eq!(get("savefile_concat"), "/savefile");
    }
}
