use super::*;
use dm::ast::{Expression, ProcDeclKind, Statement, Term};
use std::borrow::Cow;

/// Index over every method's names, used to resolve call(object, "text") and hascall().
#[derive(Default)]
pub(crate) struct ProcNames {
    /// `set name` text -> path names of the procs using it.
    given: HashMap<String, Vec<&'static str>>,
    /// By symbol: what else can answer to this path name.
    rivals: Vec<u8>,
    /// (type, text, the object has its own `verbs` list) -> proc entry, for texts no listed verb answers to.
    found: std::cell::RefCell<HashMap<(NodeIndex, Sym, bool), u32>>,
}

/// Another proc of some type has this text as its `set name`.
const GIVEN: u8 = 1;
/// Unrelated types declare the name too, at least one as a verb that can be added to any `verbs` list.
const ADDED: u8 = 2;

impl Vm {
    /// The name BYOND shows for a proc: its `set name`, else the path name with spaces for underscores.
    pub(crate) fn proc_shown_name<'a>(&self, owner: NodeIndex, name: &'a str) -> Cow<'a, str> {
        match &self.verb_settings(owner, name).display {
            Some(given) => Cow::Owned(given.clone()),
            None if name.contains('_') => Cow::Owned(name.replace('_', " ")),
            None => Cow::Borrowed(name),
        }
    }

    /// Whether a proc with exactly this path name may lose to another one, so that a direct lookup is not enough.
    #[inline]
    pub(crate) fn proc_text_contested(&mut self, id: ObjId, text: Sym) -> bool {
        if self.caches.proc_names.is_none() {
            self.build_proc_names();
        }
        let rivals = self.caches.proc_names.as_ref().and_then(|n| n.rivals.get(text.0 as usize)).copied().unwrap_or(0);
        rivals != 0 && (rivals & GIVEN != 0 || self.live_verbs(id).is_some())
    }

    #[cold]
    fn build_proc_names(&mut self) {
        let tree: &'static ObjectTree = self.tree;
        let root = tree.root().index();
        let mut given: HashMap<String, Vec<&'static str>> = HashMap::default();
        let mut declared: HashMap<&'static str, (u32, bool)> = HashMap::default();
        let mut add = |name: &'static str, text: Option<&str>| {
            let Some(text) = text else { return };
            let names = given.entry(text.to_owned()).or_default();
            if !names.contains(&name) {
                names.push(name);
            }
        };
        for ty in tree.iter_types().map(|t| t.index()).filter(|t| *t != root) {
            for (name, proc) in &tree[ty].procs {
                if let Some(d) = &proc.declaration {
                    let seen = declared.entry(name.as_str()).or_default();
                    seen.0 += 1;
                    seen.1 |= d.kind == ProcDeclKind::Verb;
                }
                add(name.as_str(), given_name(proc.value.iter().map(|v| self.active_proc(v))));
            }
        }
        for (name, chain) in self.hot_proc_chains.iter().filter(|(k, _)| k.0 != root).map(|(_, v)| v) {
            add(name, given_name(chain.iter().copied()));
        }
        let mut rivals = Vec::new();
        let mut mark = |sym: Sym, flag: u8| {
            let at = sym.0 as usize;
            if rivals.len() <= at {
                rivals.resize(at + 1, 0);
            }
            rivals[at] |= flag;
        };
        for (text, names) in &given {
            if names.iter().any(|name| name != text) {
                mark(self.syms.intern(text), GIVEN);
            }
        }
        for (name, (count, verb)) in declared {
            if count > 1 && verb {
                mark(self.syms.intern(name), ADDED);
            }
        }
        self.caches.proc_names = Some(Rc::new(ProcNames { given, rivals, found: Default::default() }));
    }

    /// The entry of the proc call(object, "text") runs. Listed verbs win over plain procs, and shown names over path names.
    pub(crate) fn proc_by_text(&mut self, id: ObjId, ty: NodeIndex, text: &str) -> Option<u32> {
        if self.caches.proc_names.is_none() {
            self.build_proc_names();
        }
        let names = self.caches.proc_names.clone()?;
        let given = names.given.get(text).map(Vec::as_slice).unwrap_or_default();
        let live = self.live_verbs(id);
        if let Some(verb) = live.as_ref().and_then(|verbs| self.live_verb_by_text(ty, verbs, given, text)) {
            return Some(self.found_entry(verb));
        }
        let known = self.sym_opt(text).and_then(|sym| names.found.borrow().get(&(ty, sym, live.is_some())).copied());
        if known.is_some() {
            return known;
        }
        let found = self.type_proc_by_text(ty, given, text, live.is_none())?;
        let entry = self.found_entry(found);
        let sym = self.intern(text);
        names.found.borrow_mut().insert((ty, sym, live.is_some()), entry);
        Some(entry)
    }

    fn found_entry(&mut self, (owner, idx, name): (NodeIndex, usize, &'static str)) -> u32 {
        let sym = self.intern(name);
        self.resolve_proc_entry(owner, idx, sym, name)
    }

    fn live_verb_by_text(&self, ty: NodeIndex, verbs: &ListRef, given: &[&str], text: &str) -> Option<(NodeIndex, usize, &'static str)> {
        let mut best = None;
        let mut added = false;
        for (at, item) in verbs.borrow().items.iter().enumerate() {
            let Value::ProcRef(verb) = item else { continue };
            let (Some(from), name) = (verb.ty, &*verb.name) else { continue };
            added |= !self.is_subtype(ty, from);
            if name != text && !given.contains(&name) && !shown_as(name, text) {
                continue;
            }
            // An inherited verb stands for its latest override.
            let from = if self.is_subtype(ty, from) { ty } else { from };
            let Some((owner, idx)) = self.find_proc(from, name) else { continue };
            let Some(shown) = self.answers_to(owner, name, text) else { continue };
            // Only entries after the type's own initial verbs are in the order they were added.
            let rank = if added { (shown, at + 1, (0, 0)) } else { (shown, 0, self.declaration_rank(owner, idx, name)) };
            if best.as_ref().is_none_or(|(top, _)| rank > *top) {
                best = Some((rank, (owner, idx, self.proc_static_name(owner, name)?)));
            }
        }
        best.map(|(_, found)| found)
    }

    fn type_proc_by_text(&self, ty: NodeIndex, given: &[&str], text: &str, verbs_listed: bool) -> Option<(NodeIndex, usize, &'static str)> {
        let path = if text.contains(' ') { Cow::Owned(text.replace(' ', "_")) } else { Cow::Borrowed(text) };
        given
            .iter()
            .copied()
            .chain(std::iter::once(path.as_ref()))
            .filter_map(|name| {
                let (owner, idx) = self.find_proc(ty, name)?;
                let shown = self.answers_to(owner, name, text)?;
                let verb = verbs_listed && self.is_verb(owner, name);
                Some(((verb, verb && shown, self.declaration_rank(owner, idx, name)), (owner, idx, name)))
            })
            .max_by_key(|(rank, _)| *rank)
            .and_then(|(_, (owner, idx, name))| Some((owner, idx, self.proc_static_name(owner, name)?)))
    }

    /// Some(true) when `text` is the proc's shown name, Some(false) when it is only its path name.
    fn answers_to(&self, owner: NodeIndex, name: &str, text: &str) -> Option<bool> {
        let shown = match &self.verb_settings(owner, name).display {
            Some(given) => given == text,
            None => shown_as(name, text),
        };
        (shown || name == text).then_some(shown)
    }

    fn live_verbs(&self, id: ObjId) -> Option<ListRef> {
        match self.obj(id)?.vars.get_sym(sym::VERBS) {
            Some(Value::List(verbs)) => Some(verbs.clone()),
            _ => None,
        }
    }

    fn is_verb(&self, mut owner: NodeIndex, name: &str) -> bool {
        loop {
            if let Some(d) = self.ty(owner).procs.get(name).and_then(|p| p.declaration.as_ref()) {
                return d.kind == ProcDeclKind::Verb;
            }
            let Some(parent) = self.ty(owner).parent_type_index() else { return false };
            owner = parent;
        }
    }

    /// Orders one type's procs: the most derived type wins, then the latest declaration.
    fn declaration_rank(&self, owner: NodeIndex, idx: usize, name: &str) -> (usize, usize) {
        let depth = std::iter::successors(Some(owner), |t| self.ty(*t).parent_type_index()).count();
        (depth, self.active_proc_at(owner, idx, name).map_or(0, |v| v.declaration_order))
    }
}

fn given_name<'a>(bodies: impl Iterator<Item = &'a dm::objtree::ProcValue>) -> Option<&'a str> {
    bodies
        .filter_map(|v| v.code.as_ref())
        .flat_map(|code| code.iter())
        .filter_map(|st| match &st.elem {
            Statement::Setting { name, value: Expression::Base { term, follow }, .. } if name.as_str() == "name" && follow.is_empty() => match &term.elem {
                Term::String(text) => Some(text.as_str()),
                _ => None,
            },
            _ => None,
        })
        .last()
}

/// Whether `text` is `name` with every underscore turned into a space.
fn shown_as(name: &str, text: &str) -> bool {
    name.len() == text.len() && name.bytes().zip(text.bytes()).all(|(n, t)| if n == b'_' { t == b' ' } else { n == t })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_finds_a_proc_by_shown_or_path_name() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("test.dme");
        std::fs::write(&dme, r#"
/obj/a/proc/do_it()
/obj/a/proc/clash_me()
/obj/a/verb/verb_two()
    set name = "clash_me"
/obj/a/b/do_it()
/obj/a/b/verb_two()
/obj/other/verb/do_it()
/proc/add(obj/A)
    A.verbs += /obj/other/verb/do_it
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        let [a, b, other] = ["/obj/a", "/obj/a/b", "/obj/other"].map(|path| vm.find_type(path).unwrap());
        let obj = vm.instantiate(b).unwrap();
        let find = |vm: &mut Vm, text: &str| {
            let entry = vm.proc_by_text(obj, b, text)? as usize;
            Some((vm.proc_entries[entry].ty, vm.proc_entries[entry].pname))
        };
        for round in 0..4 {
            assert_eq!(find(&mut vm, "do_it"), Some((b, "do_it")));
            assert_eq!(find(&mut vm, "do it"), Some((b, "do_it")));
            assert_eq!(find(&mut vm, "clash_me"), Some((b, "verb_two")));
            assert_eq!(find(&mut vm, "clash me"), Some((a, "clash_me")));
            for miss in ["Do It", "do-it", "do it ", "verb two", ""] {
                assert_eq!(find(&mut vm, miss), None, "{miss:?}");
            }
            if round == 1 {
                vm.invalidate_proc_settings(&HashSet::default());
            }
        }
        assert_eq!(vm.proc_shown_name(b, "verb_two"), "clash_me");
        assert_eq!(vm.proc_shown_name(b, "do_it"), "do it");

        let [plain, clash] = ["do_it", "clash_me"].map(|name| vm.intern(name));
        assert!(!vm.proc_text_contested(obj, plain));
        assert!(vm.proc_text_contested(obj, clash));
        let mut frame = Frame::new(Value::Null, Value::Null);
        vm.call_global_pub(&mut frame, "add", vec![(None, Value::Ref(obj))]).unwrap();
        assert!(vm.proc_text_contested(obj, plain));
        assert_eq!(find(&mut vm, "do_it"), Some((other, "do_it")));
    }
}
