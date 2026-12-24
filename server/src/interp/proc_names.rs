use super::*;
use dm::ast::{Expression, ProcDeclKind, Statement, Term};
use smallvec::SmallVec;
use std::borrow::Cow;
use std::cell::RefCell;

type ResolvedProc = (NodeIndex, usize, &'static str);

const MAX_FOUND_CACHE: usize = 65_536;

#[derive(Clone, Default)]
struct FoundCache {
    map: HashMap<NodeIndex, HashMap<Box<str>, Option<ResolvedProc>>>,
    len: usize,
}

/// Index over every method's names, used to resolve call(object, "text") and hascall().
#[derive(Clone, Default)]
pub(crate) struct ProcNames {
    /// `set name` text (borrowed directly from AST `Term::String`) -> path names of the procs using it.
    given: HashMap<&'static str, SmallVec<[&'static str; 1]>>,
    /// Path name -> rival flags (`GIVEN` and/or `ADDED`), keyed by `&'static str` so lookups avoid `Sym` interning.
    rivals: HashMap<&'static str, u8>,
    /// `method_layout(ty)` -> query text -> resolved type proc (including cached `None` misses).
    found: RefCell<FoundCache>,
}

impl ProcNames {
    pub(crate) fn approx_heap_bytes(&self) -> usize {
        use std::mem::size_of;
        fn map_b<K, V>(m: &HashMap<K, V>) -> usize {
            m.capacity() * (size_of::<(K, V)>() + 1)
        }
        let given_spilled: usize = self
            .given
            .values()
            .filter(|v| v.spilled())
            .map(|v| v.capacity() * size_of::<&'static str>())
            .sum();
        let found = self.found.borrow();
        let found_inner: usize = found
            .map
            .values()
            .map(|inner| map_b(inner) + inner.keys().map(|k| k.len()).sum::<usize>())
            .sum();
        size_of::<[usize; 2]>()
            + size_of::<Self>()
            + map_b(&self.given)
            + given_spilled
            + map_b(&self.rivals)
            + map_b(&found.map)
            + found_inner
    }
}

/// Another proc of some type has this text as its `set name`.
const GIVEN: u8 = 1;
/// Multiple proc/override slots share this path name across the tree (any proc or global proc can be added to `.verbs`).
const ADDED: u8 = 2;

#[inline]
fn add_given(
    given: &mut HashMap<&'static str, SmallVec<[&'static str; 1]>>,
    rivals: &mut HashMap<&'static str, u8>,
    name: &'static str,
    text: &'static str,
) {
    let names = given.entry(text).or_default();
    if !names.contains(&name) {
        names.push(name);
    }
    if name != text {
        *rivals.entry(text).or_default() |= GIVEN;
    }
}

impl Vm {
    #[inline]
    pub(crate) fn hot_proc_chain(&self, ty: NodeIndex, name: &str) -> Option<&[&'static dm::objtree::ProcValue]> {
        if self.hot_proc_chains.is_empty() {
            return None;
        }
        let sym = self.sym_opt(name)?;
        self.hot_proc_chains.get(&(ty, sym)).map(|(_, chain)| chain.as_slice())
    }

    /// The name BYOND shows for a proc: its `set name`, else the path name with spaces for underscores.
    pub(crate) fn proc_shown_name<'a>(&self, owner: NodeIndex, name: &'a str) -> Cow<'a, str> {
        match &self.verb_settings(owner, name).display {
            Some(given) => Cow::Owned(given.clone()),
            None if name.contains('_') => Cow::Owned(name.replace('_', " ")),
            None => Cow::Borrowed(name),
        }
    }

    fn proc_names(&self) -> Rc<ProcNames> {
        if let Some(cached) = self.caches.proc_names.borrow().as_ref() {
            return cached.clone();
        }
        let built = Rc::new(self.build_proc_names());
        *self.caches.proc_names.borrow_mut() = Some(built.clone());
        built
    }

    /// Whether a proc with exactly this path name may lose to another one, so that a direct lookup is not enough.
    #[inline]
    pub(crate) fn proc_text_contested(&self, id: ObjId, text: &str) -> bool {
        if self.caches.proc_names.borrow().is_none() {
            let built = Rc::new(self.build_proc_names());
            *self.caches.proc_names.borrow_mut() = Some(built);
        }
        let rivals = self
            .caches
            .proc_names
            .borrow()
            .as_ref()
            .and_then(|n| n.rivals.get(text).copied())
            .unwrap_or(0);
        rivals != 0 && (rivals & GIVEN != 0 || self.live_verbs(id).is_some())
    }

    #[cold]
    fn build_proc_names(&self) -> ProcNames {
        let tree: &'static ObjectTree = self.tree;
        let root = tree.root().index();
        let mut given: HashMap<&'static str, SmallVec<[&'static str; 1]>> = HashMap::default();
        let mut def_counts: HashMap<&'static str, u32> = HashMap::default();
        let mut rivals: HashMap<&'static str, u8> = HashMap::default();

        for ty in tree.iter_types().map(|t| t.index()) {
            let is_root = ty == root;
            for (name, proc) in &tree[ty].procs {
                let name = name.as_str();
                if let Some(chain) = self.hot_proc_chain(ty, name) {
                    let count = if is_root {
                        chain.iter().filter(|pv| !pv.location.is_builtins()).count()
                    } else {
                        chain.len()
                    };
                    if count > 0 {
                        *def_counts.entry(name).or_default() += count as u32;
                    }
                    if let Some(text) = given_name(chain.iter().copied()) {
                        add_given(&mut given, &mut rivals, name, text);
                    }
                } else {
                    let count = if is_root {
                        proc.value.iter().filter(|pv| !pv.location.is_builtins()).count()
                    } else {
                        proc.value.len()
                    };
                    if count > 0 {
                        *def_counts.entry(name).or_default() += count as u32;
                    }
                    if let Some(text) = given_name(proc.value.iter().map(|v| self.active_proc(v))) {
                        add_given(&mut given, &mut rivals, name, text);
                    }
                }
            }
        }
        for (&(ty, _), &(name, ref chain)) in &self.hot_proc_chains {
            if tree[ty].procs.contains_key(name) {
                continue;
            }
            let is_root = ty == root;
            let count = if is_root {
                chain.iter().filter(|pv| !pv.location.is_builtins()).count()
            } else {
                chain.len()
            };
            if count > 0 {
                *def_counts.entry(name).or_default() += count as u32;
            }
            if let Some(text) = given_name(chain.iter().copied()) {
                add_given(&mut given, &mut rivals, name, text);
            }
        }
        for (name, count) in def_counts {
            if count > 1 {
                *rivals.entry(name).or_default() |= ADDED;
            }
        }
        ProcNames { given, rivals, found: Default::default() }
    }

    /// Incrementally patch `ProcNames` after hot-reload instead of rescanning the entire object tree.
    pub(crate) fn patch_proc_names(&mut self, names: &HashSet<&'static str>) {
        let Some(mut rc) = self.caches.proc_names.get_mut().take() else {
            return;
        };
        let pn = Rc::make_mut(&mut rc);
        {
            let mut found = pn.found.borrow_mut();
            found.map.clear();
            found.len = 0;
        }
        if names.is_empty() {
            *self.caches.proc_names.get_mut() = Some(rc);
            return;
        }
        // Remove stale `given` entries contributed by any modified proc name.
        let mut empty_keys: Vec<&'static str> = Vec::new();
        for (&text, list) in &mut pn.given {
            let before = list.len();
            list.retain(|n| !names.contains(n));
            if list.len() != before {
                if !list.iter().any(|&n| n != text) {
                    if let Some(flags) = pn.rivals.get_mut(text) {
                        *flags &= !GIVEN;
                        if *flags == 0 {
                            pn.rivals.remove(text);
                        }
                    }
                }
                if list.is_empty() {
                    empty_keys.push(text);
                }
            }
        }
        for key in empty_keys {
            pn.given.remove(key);
        }

        let tree: &'static ObjectTree = self.tree;
        let root = tree.root().index();
        let name_syms: Vec<(&'static str, Option<Sym>)> = names.iter().map(|&n| (n, self.sym_opt(n))).collect();
        let mut def_counts: HashMap<&'static str, u32> = HashMap::default();
        for ty in tree.iter_types().map(|t| t.index()) {
            let is_root = ty == root;
            for &(name, sym) in &name_syms {
                let chain_opt = sym.and_then(|s| self.hot_proc_chains.get(&(ty, s)).map(|(_, c)| c.as_slice()));
                if let Some(chain) = chain_opt {
                    let count = if is_root {
                        chain.iter().filter(|pv| !pv.location.is_builtins()).count()
                    } else {
                        chain.len()
                    };
                    if count > 0 {
                        *def_counts.entry(name).or_default() += count as u32;
                    }
                    if let Some(text) = given_name(chain.iter().copied()) {
                        add_given(&mut pn.given, &mut pn.rivals, name, text);
                    }
                } else if let Some(proc) = tree[ty].procs.get(name) {
                    let count = if is_root {
                        proc.value.iter().filter(|pv| !pv.location.is_builtins()).count()
                    } else {
                        proc.value.len()
                    };
                    if count > 0 {
                        *def_counts.entry(name).or_default() += count as u32;
                    }
                    if let Some(text) = given_name(proc.value.iter().map(|v| self.active_proc(v))) {
                        add_given(&mut pn.given, &mut pn.rivals, name, text);
                    }
                }
            }
        }
        for &(name, _) in &name_syms {
            let count = def_counts.get(name).copied().unwrap_or(0);
            if count > 1 {
                *pn.rivals.entry(name).or_default() |= ADDED;
            } else if let Some(flags) = pn.rivals.get_mut(name) {
                *flags &= !ADDED;
                if *flags == 0 {
                    pn.rivals.remove(name);
                }
            }
        }
        *self.caches.proc_names.get_mut() = Some(rc);
    }

    /// Pure read-only resolution of `call(object, "text")` and `hascall(object, "text")`.
    /// Never compiles bytecode and never interns arbitrary strings into `self.syms`.
    pub(crate) fn resolve_proc_by_text(&self, id: ObjId, ty: NodeIndex, text: &str) -> Option<ResolvedProc> {
        let names = self.proc_names();
        let given = names.given.get(text).map(SmallVec::as_slice).unwrap_or_default();
        if let Some(verbs) = self.live_verbs(id) {
            if let Some(verb) = self.live_verb_by_text(&verbs, given, text) {
                return Some(verb);
            }
        }
        let layout = self.method_layout(ty);
        if let Some(&cached) = names.found.borrow().map.get(&layout).and_then(|m| m.get(text)) {
            return cached;
        }
        let resolved = self.type_proc_by_text(ty, given, text);
        let mut found = names.found.borrow_mut();
        if found.len >= MAX_FOUND_CACHE {
            found.map.clear();
            found.len = 0;
        }
        let entry = found.map.entry(layout).or_default();
        if entry.insert(text.into(), resolved).is_none() {
            found.len += 1;
        }
        resolved
    }

    /// Read-only existence check for `hascall(object, "text")`.
    #[inline]
    pub(crate) fn has_proc_by_text(&self, id: ObjId, ty: NodeIndex, text: &str) -> bool {
        self.resolve_proc_by_text(id, ty, text).is_some()
    }

    /// The entry of the proc call(object, "text") runs. Listed verbs win over plain procs, and shown names over path names.
    pub(crate) fn proc_by_text(&mut self, id: ObjId, ty: NodeIndex, text: &str) -> Option<u32> {
        let found = self.resolve_proc_by_text(id, ty, text)?;
        Some(self.found_entry(found))
    }

    fn found_entry(&mut self, (owner, idx, name): ResolvedProc) -> u32 {
        let sym = self.intern(name);
        self.resolve_proc_entry(owner, idx, sym, name)
    }

    fn resolve_global_procref_target(&self, root: NodeIndex, name: &str, idx: Option<usize>) -> Option<(NodeIndex, usize)> {
        if let Some(i) = idx {
            if i < self.active_proc_chain_len(root, name) {
                return Some((root, i));
            }
        }
        let sym = self.sym_opt(name)?;
        let &(idx, _, _) = self.root_user_procs.get(&sym)?;
        Some((root, idx))
    }

    fn live_verb_by_text(&self, verbs: &ListRef, given: &[&str], text: &str) -> Option<ResolvedProc> {
        let root = self.tree.root().index();
        let mut path_match: Option<ResolvedProc> = None;
        for item in &verbs.borrow().items {
            let Value::ProcRef(verb) = item else { continue };
            if verb.is_group() {
                continue;
            }
            let name = verb.name.as_ref();
            if name != text && !given.contains(&name) && !shown_as(name, text) {
                continue;
            }
            let Some((owner, idx)) = (match verb.ty {
                Some(from) => self.resolve_procref_target(from, name, verb.idx),
                None if verb.global => self.resolve_global_procref_target(root, name, verb.idx),
                None => None,
            }) else {
                continue;
            };
            let Some(shown) = self.answers_to(owner, name, text) else { continue };
            let Some(pname) = self.proc_static_name(owner, name) else { continue };
            if shown {
                return Some((owner, idx, pname));
            }
            if path_match.is_none() {
                path_match = Some((owner, idx, pname));
            }
        }
        path_match
    }

    fn type_proc_by_text(&self, ty: NodeIndex, given: &[&str], text: &str) -> Option<ResolvedProc> {
        let path = if text.contains(' ') { Cow::Owned(text.replace(' ', "_")) } else { Cow::Borrowed(text) };
        given
            .iter()
            .copied()
            .chain(std::iter::once(path.as_ref()))
            .filter_map(|name| {
                let (owner, idx) = self.find_proc(ty, name)?;
                let shown = self.answers_to(owner, name, text)?;
                let verb = self.is_verb(owner, name);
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

    pub(crate) fn is_verb(&self, mut owner: NodeIndex, name: &str) -> bool {
        let sym = (!self.hot_proc_chains.is_empty()).then(|| self.sym_opt(name)).flatten();
        loop {
            if let Some(d) = self.ty(owner).procs.get(name).and_then(|p| p.declaration.as_ref()) {
                return d.kind == ProcDeclKind::Verb;
            }
            if let Some(s) = sym {
                if let Some((_, chain)) = self.hot_proc_chains.get(&(owner, s)) {
                    if chain.iter().any(|pv| pv.is_declaration) {
                        return false;
                    }
                }
            }
            let Some(parent) = self.ty(owner).parent_type_index() else { return false };
            owner = parent;
        }
    }

    /// Orders one type's procs: the most derived ancestor wins, then the latest declaration.
    /// Candidates all come from `find_proc(ty, _)`, so their owners lie on `ty`'s ancestor chain
    /// where preorder `subtree_ranges[owner].start` strictly increases with inheritance depth.
    #[inline]
    fn declaration_rank(&self, owner: NodeIndex, idx: usize, name: &str) -> (u32, usize) {
        (
            self.caches.subtree_ranges[owner.index()].start,
            self.active_proc_at(owner, idx, name).map_or(0, |v| v.declaration_order),
        )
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

        assert!(!vm.proc_text_contested(obj, "do_it"));
        assert!(vm.proc_text_contested(obj, "clash_me"));
        let mut frame = Frame::new(Value::Null, Value::Null);
        vm.call_global_pub(&mut frame, "add", vec![(None, Value::Ref(obj))]).unwrap();
        assert!(vm.proc_text_contested(obj, "do_it"));
        assert_eq!(find(&mut vm, "do_it"), Some((other, "do_it")));
    }

    #[test]
    fn hascall_is_read_only_no_compile_no_intern_and_caches_misses() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("readonly.dme");
        std::fs::write(&dme, r#"
/obj/a/proc/my_proc()
    set name = "Fancy Name"
    return 1
/obj/a/sub
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        let sub = vm.find_type("/obj/a/sub").unwrap();
        let obj = vm.instantiate(sub).unwrap();

        let entries_before = vm.proc_entries.len();
        assert!(vm.has_proc_by_text(obj, sub, "Fancy Name"));
        assert!(vm.has_proc_by_text(obj, sub, "my_proc"));
        assert!(!vm.has_proc_by_text(obj, sub, "totally_unknown_miss_1"));
        assert!(!vm.has_proc_by_text(obj, sub, "totally unknown miss 2"));
        // Read-only queries must not compile bytecode entries or intern unknown strings.
        assert_eq!(vm.proc_entries.len(), entries_before);
        assert!(vm.sym_opt("totally_unknown_miss_1").is_none());
        assert!(vm.sym_opt("totally unknown miss 2").is_none());
        assert!(vm.sym_opt("Fancy Name").is_none());
        // Misses are cached under `method_layout(sub)`.
        let layout = vm.method_layout(sub);
        let pn = vm.caches.proc_names.borrow().clone().unwrap();
        assert_eq!(
            pn.found.borrow().map.get(&layout).and_then(|m| m.get("totally_unknown_miss_1")),
            Some(&None)
        );
        assert!(pn.approx_heap_bytes() > 0);
    }

    #[test]
    fn hot_reload_proc_chain_updates_set_name_incrementally() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("hot.dme");
        std::fs::write(&dme, r#"
/obj/a/proc/old_one()
    set name = "Old Label"
    return "old"
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        let a = vm.find_type("/obj/a").unwrap();
        let obj = vm.instantiate(a).unwrap();

        assert!(vm.has_proc_by_text(obj, a, "Old Label"));
        assert!(!vm.has_proc_by_text(obj, a, "Hot Label"));

        // Parse a hot-reloaded fragment defining a new proc with `set name = "Hot Label"`.
        let hot_dme = dir.path().join("hot2.dme");
        std::fs::write(&hot_dme, r#"
/obj/a/proc/old_one()
    set name = "Renamed Label"
    return "renamed"
/obj/a/proc/brand_new()
    set name = "Hot Label"
    return "hot"
"#).unwrap();
        let (_ctx2, tree2, _) = crate::load(&hot_dme, false, None).unwrap();
        let a2 = tree2.find("/obj/a").unwrap();
        let new_old = a2.procs.get("old_one").unwrap().value.clone();
        let new_brand = a2.procs.get("brand_new").unwrap().value.clone();

        let mut affected_types = HashSet::default();
        let mut affected_names = HashSet::default();
        affected_types.insert(a);
        affected_names.insert(vm.install_proc_chain(HotProcChainPatch {
            ty: a,
            name: "old_one".into(),
            values: new_old,
        }).unwrap());
        affected_names.insert(vm.install_proc_chain(HotProcChainPatch {
            ty: a,
            name: "brand_new".into(),
            values: new_brand,
        }).unwrap());
        vm.invalidate_structural_procs(&affected_types, &affected_names);

        assert!(!vm.has_proc_by_text(obj, a, "Old Label"));
        assert!(vm.has_proc_by_text(obj, a, "Renamed Label"));
        assert!(vm.has_proc_by_text(obj, a, "Hot Label"));
        assert_eq!(vm.proc_shown_name(a, "old_one"), "Renamed Label");
        assert_eq!(vm.proc_shown_name(a, "brand_new"), "Hot Label");
    }
}
