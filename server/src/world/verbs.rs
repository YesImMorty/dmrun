use std::rc::Rc;
use dm::objtree::NodeIndex;
use serde_json::json;
use crate::fast::HashSet;
use crate::interp::*;
use crate::value::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VerbSettings {
    pub display: Option<String>,
    pub display_norm: Option<Box<str>>,
    pub desc: Option<String>,
    pub category: Option<String>,
    pub hidden: bool,
    pub(crate) invisibility: i16,
    pub instant: bool,
    pub popup_menu: bool,
    pub(crate) source: Option<super::context_menu::Scope>,
}

impl Default for VerbSettings {
    fn default() -> Self {
        Self {
            display: None,
            display_norm: None,
            desc: None,
            category: None,
            hidden: false,
            invisibility: 0,
            instant: false,
            popup_menu: true,
            source: None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CachedVerb {
    pub name: &'static str,
    pub owner: NodeIndex,
    pub name_norm: Box<str>,
    pub settings: Rc<VerbSettings>,
}

/// Normalize a verb command name the way BYOND compares commands
/// (case-insensitive, spaces and underscores normalized to hyphens).
pub(crate) fn norm_verb_name(s: &str) -> String {
    if s.is_ascii() {
        let mut out = String::with_capacity(s.len());
        for b in s.bytes() {
            out.push(match b {
                b'A'..=b'Z' => (b + 32) as char,
                b' ' | b'_' => '-',
                _ => b as char,
            });
        }
        return out;
    }
    s.to_lowercase().replace([' ', '_'], "-")
}

/// Zero-allocation comparison against an already normalized command name.
#[inline]
pub(crate) fn verb_matches_norm(raw: &str, want: &str) -> bool {
    if raw.is_ascii() && want.is_ascii() {
        let rb = raw.as_bytes();
        let wb = want.as_bytes();
        if rb.len() != wb.len() {
            return false;
        }
        return rb.iter().zip(wb.iter()).all(|(&r, &w)| {
            let mapped = match r {
                b'A'..=b'Z' => r + 32,
                b' ' | b'_' => b'-',
                _ => r,
            };
            mapped == w
        });
    }
    norm_verb_name(raw) == want
}

/// The last verb list a client got and what it was built from.
#[derive(Default)]
pub struct SentVerbs {
    mob: VerbSource,
    client: VerbSource,
    names: Vec<String>,
}

#[derive(Default)]
enum VerbSource {
    #[default]
    Unsent,
    Type(NodeIndex),
    List(Vec<Rc<ProcRef>>),
}

impl Vm {
    fn parse_verb_settings(&self, owner: NodeIndex, name: &str) -> VerbSettings {
        let mut settings = self.parent_type_of(owner)
            .and_then(|parent| self.find_proc(parent, name))
            .map(|(parent, _)| (*self.verb_settings(parent, name)).clone())
            .unwrap_or_default();
        let mut apply_code = |code: &[dm::ast::Spanned<dm::ast::Statement>]| {
            for st in code {
                if let dm::ast::Statement::Setting { name: n, value, mode } = &st.elem {
                    let term = match value {
                        dm::ast::Expression::Base { term, follow } if follow.is_empty() => Some(&term.elem),
                        _ => None,
                    };
                    let bool_val = match term {
                        Some(dm::ast::Term::Int(i)) => Some(*i != 0),
                        Some(dm::ast::Term::Ident(i)) if i.as_str() == "TRUE" => Some(true),
                        Some(dm::ast::Term::Ident(i)) if i.as_str() == "FALSE" => Some(false),
                        _ => None,
                    };
                    match (n.as_str(), term) {
                        ("src", _) => settings.source = Some(super::context_menu::Scope::parse(value, *mode)),
                        ("name", Some(dm::ast::Term::String(t))) => {
                            settings.display = Some(t.to_string());
                            settings.display_norm = Some(norm_verb_name(t).into_boxed_str());
                        }
                        ("desc", Some(dm::ast::Term::String(t))) => settings.desc = Some(t.to_string()),
                        ("category", Some(dm::ast::Term::String(t))) => settings.category = Some(t.to_string()),
                        ("category", Some(dm::ast::Term::Null)) => settings.category = Some(String::new()),
                        ("invisibility" | "visibility", Some(dm::ast::Term::Int(i))) => settings.invisibility = (*i).clamp(0, 101) as i16,
                        ("hidden", _) => if let Some(b) = bool_val { settings.hidden = b; },
                        ("instant", _) => if let Some(b) = bool_val { settings.instant = b; },
                        ("popup_menu", _) => if let Some(b) = bool_val { settings.popup_menu = b; },
                        _ => {}
                    }
                }
            }
        };
        if let Some(chain) = self.hot_proc_chain(owner, name) {
            for pv in chain {
                if let Some(code) = pv.code.as_ref() {
                    apply_code(code);
                }
            }
            return settings;
        }
        let Some(proc) = self.ty(owner).procs.get(name) else { return settings };
        for v in &proc.value {
            if let Some(code) = self.active_proc(v).code.as_ref() {
                apply_code(code);
            }
        }
        settings
    }

    /// Cached verb `set` metadata per declaring type and proc name.
    pub(crate) fn verb_settings(&self, owner: NodeIndex, name: &str) -> Rc<VerbSettings> {
        if let Some(cached) = self.caches.verb_settings.borrow().get(&owner).and_then(|m| m.get(name)).cloned() {
            return cached;
        }
        let parsed = Rc::new(self.parse_verb_settings(owner, name));
        if let Some(static_name) = self.proc_static_name(owner, name) {
            self.caches
                .verb_settings
                .borrow_mut()
                .entry(owner)
                .or_default()
                .insert(static_name, parsed.clone());
        }
        parsed
    }

    /// Resolve `(callee_ty, proc_name)` to `(defining_owner, VerbSettings)`, cached permanently on immutable tree entries.
    fn resolve_verb_entry(&self, ty: NodeIndex, name: &str) -> (NodeIndex, Rc<VerbSettings>) {
        if let Some(hit) = self.caches.resolved_verbs.borrow().get(&ty).and_then(|m| m.get(name)).cloned() {
            return hit;
        }
        let owner = self.find_proc(ty, name).map(|p| p.0).unwrap_or(ty);
        let settings = self.verb_settings(owner, name);
        if let Some(static_name) = self.proc_static_name(owner, name) {
            self.caches
                .resolved_verbs
                .borrow_mut()
                .entry(ty)
                .or_default()
                .insert(static_name, (owner, settings.clone()));
        }
        (owner, settings)
    }

    /// Cached declared verbs for a DM type in inheritance order (most derived first).
    pub(crate) fn type_verbs(&self, ty: NodeIndex) -> Rc<Vec<CachedVerb>> {
        if let Some(cached) = self.caches.type_verbs.borrow().get(&ty).cloned() {
            return cached;
        }
        let root = self.tree.root().index();
        let mut out: Vec<CachedVerb> = Vec::new();
        let mut seen: HashSet<&'static str> = HashSet::default();
        let mut cur = Some(ty);
        while let Some(t) = cur {
            if t == root {
                break;
            }
            for name in self.ty(t).procs.keys() {
                let name = name.as_str();
                if self
                    .proc_decl(t, name)
                    .is_some_and(|d| d.kind == dm::ast::ProcDeclKind::Verb)
                    && seen.insert(name)
                {
                    let settings = self.verb_settings(t, name);
                    out.push(CachedVerb {
                        name,
                        owner: t,
                        name_norm: norm_verb_name(name).into_boxed_str(),
                        settings,
                    });
                }
            }
            if !self.hot_proc_chains.is_empty() && self.hot_proc_types.contains(&t) {
                for (&(ht, _), entry) in &self.hot_proc_chains {
                    if ht != t || self.ty(t).procs.contains_key(entry.name) {
                        continue;
                    }
                    if entry
                        .declaration
                        .is_some_and(|d| d.kind == dm::ast::ProcDeclKind::Verb)
                        && seen.insert(entry.name)
                    {
                        let settings = self.verb_settings(t, entry.name);
                        out.push(CachedVerb {
                            name: entry.name,
                            owner: t,
                            name_norm: norm_verb_name(entry.name).into_boxed_str(),
                            settings,
                        });
                    }
                }
            }
            cur = self.parent_type_of(t);
        }
        let rc = Rc::new(out);
        self.caches.type_verbs.borrow_mut().insert(ty, rc.clone());
        rc
    }

    pub(crate) fn verbs_of(&self, ty: NodeIndex) -> Vec<(String, NodeIndex)> {
        self.type_verbs(ty).iter().map(|v| (v.name.to_owned(), v.owner)).collect()
    }

    /// Return an object's live verbs, respecting materialized `verbs` lists.
    pub(crate) fn object_verbs(&self, holder: ObjId) -> Vec<(String, NodeIndex)> {
        let Some(obj) = self.obj(holder) else { return Vec::new() };
        if let Some(Value::List(l)) = obj.vars.get_sym(crate::interp::sym::VERBS) {
            let mut out: Vec<(String, NodeIndex)> = Vec::new();
            let mut seen: HashSet<(&str, NodeIndex)> = HashSet::default();
            let list = l.borrow();
            for item in &list.items {
                if let Value::ProcRef(pr) = item {
                    if let Some(t) = pr.ty {
                        if !pr.is_group() {
                            let (owner, _) = self.resolve_verb_entry(t, &pr.name);
                            let dedup_owner = if self.is_subtype(obj.ty, owner) { obj.ty } else { owner };
                            if seen.insert((pr.name.as_ref(), dedup_owner)) {
                                out.push((pr.name.to_string(), owner));
                            }
                        }
                    }
                }
            }
            return out;
        }
        self.verbs_of(obj.ty)
    }

    /// Find a verb on an object by command name (proc name or `set name`),
    /// compared the way BYOND compares commands (case-insensitive, spaces as hyphens).
    pub(crate) fn find_object_verb(&self, holder: ObjId, command: &str) -> Option<(String, NodeIndex)> {
        let obj = self.obj(holder)?;
        let want = norm_verb_name(command);
        if let Some(Value::List(l)) = obj.vars.get_sym(crate::interp::sym::VERBS) {
            for item in &l.borrow().items {
                let Value::ProcRef(pr) = item else { continue };
                let Some(t) = pr.ty else { continue };
                if pr.is_group() {
                    continue;
                }
                let (owner, settings) = self.resolve_verb_entry(t, &pr.name);
                if verb_matches_norm(&pr.name, &want) || settings.display_norm.as_deref() == Some(want.as_str()) {
                    return Some((pr.name.to_string(), owner));
                }
            }
            return None;
        }
        self.type_verbs(obj.ty)
            .iter()
            .find(|v| v.name_norm.as_ref() == want || v.settings.display_norm.as_deref() == Some(want.as_str()))
            .map(|v| (v.name.to_owned(), v.owner))
    }

    pub(crate) fn send_verbs(&mut self, client: ObjId) {
        if self.clients.get(&client).is_none_or(|c| c.native.is_some()) {
            return;
        }
        let sent = self.panel_verbs(client);
        self.send(client, json!({ "t": "verbs", "list": &sent.names }));
        if let Some(c) = self.clients.get_mut(&client) {
            c.sent_verbs = sent;
        }
    }

    /// Sends the verb lists that changed since they were last sent.
    pub(super) fn refresh_verbs(&mut self) {
        let changed: smallvec::SmallVec<[ObjId; 4]> = self
            .clients
            .iter()
            .filter(|(&id, c)| {
                c.native.is_none()
                    && (!self.verbs_from(self.client_mob(id), &c.sent_verbs.mob)
                        || !self.verbs_from(Some(id), &c.sent_verbs.client))
            })
            .map(|(&id, _)| id)
            .collect();
        for client in changed {
            let now = self.panel_verbs(client);
            if now.names != self.clients[&client].sent_verbs.names {
                self.send(client, json!({ "t": "verbs", "list": &now.names }));
            }
            if let Some(c) = self.clients.get_mut(&client) {
                c.sent_verbs = now;
            }
        }
    }

    /// The verbs a client can type: its mob's (if any) and its own, without hidden ones.
    fn panel_verbs(&self, client: ObjId) -> SentVerbs {
        let mob = self.client_mob(client);
        let mut names: Vec<String> = mob
            .into_iter()
            .chain(std::iter::once(client))
            .flat_map(|holder| self.object_verbs(holder))
            .filter(|(name, owner)| !self.verb_settings(*owner, name).hidden)
            .map(|(name, _)| name)
            .collect();
        names.sort();
        names.dedup();
        SentVerbs {
            mob: mob.map_or(VerbSource::Unsent, |m| self.verb_source(m)),
            client: self.verb_source(client),
            names,
        }
    }

    fn verb_source(&self, holder: ObjId) -> VerbSource {
        let Some(obj) = self.obj(holder) else { return VerbSource::Unsent };
        match obj.vars.get_sym(sym::VERBS) {
            Some(Value::List(l)) => VerbSource::List(l.borrow().items.iter().filter_map(proc_ref).cloned().collect()),
            _ => VerbSource::Type(obj.ty),
        }
    }

    /// Whether the holder's verbs are still the same entries, compared by pointer.
    fn verbs_from(&self, holder: Option<ObjId>, source: &VerbSource) -> bool {
        let Some(obj) = holder.and_then(|id| self.obj(id)) else {
            return matches!(source, VerbSource::Unsent);
        };
        match (obj.vars.get_sym(sym::VERBS), source) {
            (Some(Value::List(l)), VerbSource::List(sent)) => {
                let list = l.borrow();
                let mut now = list.items.iter().filter_map(proc_ref);
                sent.iter().all(|verb| now.next().is_some_and(|v| Rc::ptr_eq(v, verb))) && now.next().is_none()
            }
            (Some(Value::List(_)), _) => false,
            (_, source) => matches!(source, VerbSource::Type(ty) if *ty == obj.ty),
        }
    }

    /// Compare two entries in an atom/client `.verbs` list under BYOND's set semantics.
    pub(crate) fn verb_entry_eq(&self, a: &Value, b: &Value) -> bool {
        if a.dm_eq(b) {
            return true;
        }
        if let (Value::ProcRef(pa), Value::ProcRef(pb)) = (a, b) {
            if let (Some(ta), Some(tb)) = (pa.ty, pb.ty) {
                if pa.global == pb.global && !pa.is_group() && pa.name == pb.name {
                    return self.resolve_procref_target(ta, &pa.name, pa.idx)
                        == self.resolve_procref_target(tb, &pb.name, pb.idx);
                }
            }
        }
        false
    }

    /// Deduplicate an iterator of verb entries preserving first-seen order.
    pub(crate) fn verb_dedup_values(&self, iter: impl IntoIterator<Item = Value>) -> Vec<Value> {
        let mut out: Vec<Value> = Vec::new();
        for item in iter {
            if matches!(item, Value::Null) {
                continue;
            }
            if !out.iter().any(|existing| self.verb_entry_eq(existing, &item)) {
                out.push(item);
            }
        }
        out
    }

    fn verb_flatten_arg(&self, value: &Value) -> Vec<Value> {
        match value {
            Value::List(o) => {
                if o.borrow().contents_of().is_some() {
                    self.list_items_vec(o)
                } else {
                    o.borrow().items.to_vec()
                }
            }
            other => vec![other.clone()],
        }
    }

    /// Validate and deduplicate entries assigned to `client.verbs = value`.
    pub(crate) fn validate_verbs_assign(&self, value: &Value) -> RtResult<Vec<Value>> {
        let (valid, only_verbs) = leading_verbs(self.verb_flatten_arg(value));
        only_verbs?;
        Ok(self.verb_dedup_values(valid))
    }

    /// Prepend items from `value` to a `.verbs` list without introducing duplicates (BYOND LIFO order).
    /// The verbs in front of an entry that is not one are still added.
    pub(crate) fn verb_list_add_unique(&mut self, target: &ListRef, value: &Value) -> RtResult<()> {
        if matches!(value, Value::List(o) if Rc::ptr_eq(target, o)) {
            return Ok(());
        }
        let entries = self.verb_flatten_arg(value);
        self.verb_list_add_entries(target, entries)
    }

    fn verb_list_add_entries(&mut self, target: &ListRef, entries: Vec<Value>) -> RtResult<()> {
        let mode = self.gc_list_mode(target);
        let (incoming, only_verbs) = leading_verbs(entries);
        let mut to_add: Vec<Value> = {
            let existing = target.borrow();
            let mut acc: Vec<Value> = Vec::new();
            for item in incoming {
                if existing.items.iter().any(|e| self.verb_entry_eq(e, &item))
                    || acc.iter().any(|e| self.verb_entry_eq(e, &item))
                {
                    continue;
                }
                acc.push(item);
            }
            acc
        };
        if !to_add.is_empty() {
            for item in &to_add {
                self.gc_retain_in_mode(target, mode, item);
            }
            to_add.reverse();
            target.borrow_mut().items.insert_many(0, to_add);
        }
        only_verbs
    }

    /// Prepend items into a `.verbs` list without introducing duplicates (BYOND ignores insertion index).
    /// Returns the resulting length of the `.verbs` list for `verbs.Insert()`.
    pub(crate) fn verb_list_insert_unique(&mut self, target: &ListRef, _at: usize, args: &[Value]) -> RtResult<usize> {
        let mode = self.gc_list_mode(target);
        let mut flattened = Vec::new();
        for a in args {
            flattened.extend(self.verb_flatten_arg(a));
        }
        let (flattened, only_verbs) = leading_verbs(flattened);
        let mut to_insert: Vec<Value> = {
            let existing = target.borrow();
            let mut acc: Vec<Value> = Vec::new();
            for item in flattened {
                if existing.items.iter().any(|e| self.verb_entry_eq(e, &item))
                    || acc.iter().any(|e| self.verb_entry_eq(e, &item))
                {
                    continue;
                }
                acc.push(item);
            }
            acc
        };
        let len = if !to_insert.is_empty() {
            for item in &to_insert {
                self.gc_retain_in_mode(target, mode, item);
            }
            to_insert.reverse();
            let mut list = target.borrow_mut();
            list.items.insert_many(0, to_insert);
            list.items.len()
        } else {
            target.borrow().items.len()
        };
        only_verbs.map(|()| len)
    }

    /// Remove all matching verb entries from a `.verbs` list. Returns whether any entry was removed.
    pub(crate) fn verb_list_remove_all(&mut self, target: &ListRef, value: &Value) -> bool {
        let mode = self.gc_list_mode(target);
        let tracked = mode != crate::gc::GcListMode::None;
        let targets = self.verb_flatten_arg(value);
        if targets.is_empty() {
            return false;
        }
        let mut released = Vec::new();
        let mut removed_any = false;
        let current = target.borrow().items.to_vec();
        let mut kept: Vec<Value> = Vec::with_capacity(current.len());
        for item in current {
            if targets.iter().any(|t| self.verb_entry_eq(&item, t)) {
                removed_any = true;
                if tracked && item.is_gc() {
                    released.push(item);
                }
            } else {
                kept.push(item);
            }
        }
        if removed_any {
            target.borrow_mut().items = kept.into();
            for old in released {
                self.gc_release_in_mode(mode, &old);
            }
        }
        removed_any
    }

    /// Retain only verb entries present in `value` (`verbs &= rhs`).
    pub(crate) fn verb_list_retain_only(&mut self, target: &ListRef, value: &Value) {
        if matches!(value, Value::List(o) if Rc::ptr_eq(target, o)) {
            return;
        }
        let mode = self.gc_list_mode(target);
        let tracked = mode != crate::gc::GcListMode::None;
        let keep_set = self.verb_flatten_arg(value);
        let current = target.borrow().items.to_vec();
        let mut kept = Vec::with_capacity(current.len());
        let mut released = Vec::new();
        for item in current {
            if keep_set.iter().any(|k| self.verb_entry_eq(&item, k)) {
                kept.push(item);
            } else if tracked && item.is_gc() {
                released.push(item);
            }
        }
        target.borrow_mut().items = kept.into();
        for old in released {
            self.gc_release_in_mode(mode, &old);
        }
    }

    /// Toggle verb entries in `value` (`verbs ^= rhs`), preserving set uniqueness.
    ///
    /// Pass 1 removes any existing verb present in `rhs` (cancelling its last
    /// occurrence in `rhs`, even past invalid items). Pass 2 prepends the
    /// remaining `rhs` items via `verb_list_add_entries`, raising on the first
    /// non-proc/verb entry after adding leading valid ones.
    pub(crate) fn verb_list_xor(&mut self, target: &ListRef, value: &Value) -> RtResult<()> {
        let mut to_add = self.verb_flatten_arg(value);
        if to_add.is_empty() {
            return Ok(());
        }
        let mode = self.gc_list_mode(target);
        let tracked = mode != crate::gc::GcListMode::None;
        let current = target.borrow().items.to_vec();
        let mut kept = Vec::with_capacity(current.len());
        let mut released = Vec::new();
        let mut removed_any = false;
        for item in current {
            if let Some(pos) = to_add.iter().rposition(|rhs| self.verb_entry_eq(&item, rhs)) {
                to_add.remove(pos);
                removed_any = true;
                if tracked && item.is_gc() {
                    released.push(item);
                }
            } else {
                kept.push(item);
            }
        }
        if removed_any {
            target.borrow_mut().items = kept.into();
            for old in released {
                self.gc_release_in_mode(mode, &old);
            }
        }
        if !to_add.is_empty() {
            self.verb_list_add_entries(target, to_add)?;
        }
        Ok(())
    }
}

/// The entries up to the first one that is not a proc or verb, and the error for that one.
fn leading_verbs(mut entries: Vec<Value>) -> (Vec<Value>, RtResult<()>) {
    match entries.iter().position(|v| !matches!(v, Value::ProcRef(verb) if !verb.is_group())) {
        Some(at) => {
            entries.truncate(at);
            (entries, err("wrong type of value for list"))
        }
        None => (entries, Ok(())),
    }
}

fn proc_ref(entry: &Value) -> Option<&Rc<ProcRef>> {
    match entry {
        Value::ProcRef(verb) => Some(verb),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm_for(code: &str) -> Vm {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("test.dme");
        std::fs::write(&dme, code).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        vm
    }

    #[test]
    fn cached_verb_lookup_handles_aliases_and_materialized_verbs() {
        let mut vm = vm_for(r#"
/mob
    verb/North_Step()
        set name = "Walk North"
        set hidden = 1
        return
    verb/say(msg as text)
        set desc = "Speak"
        return
/mob/player
    verb/Ping()
        return
"#);
        let player_ty = vm.find_type("/mob/player").unwrap();
        let mob = vm.instantiate(player_ty).unwrap();

        // Direct type lookup (non-materialized .verbs): exact, set name alias, spacing/underscores, inheritance.
        assert_eq!(vm.find_object_verb(mob, "north-step").map(|(n, _)| n), Some("North_Step".to_string()));
        assert_eq!(vm.find_object_verb(mob, "walk north").map(|(n, _)| n), Some("North_Step".to_string()));
        assert_eq!(vm.find_object_verb(mob, "PING").map(|(n, _)| n), Some("Ping".to_string()));
        let settings = vm.verb_settings(vm.find_type("/mob").unwrap(), "North_Step");
        assert!(settings.hidden);
        assert_eq!(settings.display.as_deref(), Some("Walk North"));

        // Materialize mob.verbs and remove Walk North dynamically.
        let verbs_val = vm.get_var(&Value::Ref(mob), "verbs").unwrap();
        let Value::List(list_ref) = verbs_val else { panic!("expected materialized verbs list") };
        list_ref.borrow_mut().items.retain(|v| !matches!(v, Value::ProcRef(pr) if &*pr.name == "North_Step"));
        assert_eq!(vm.find_object_verb(mob, "walk north"), None);
        assert_eq!(vm.find_object_verb(mob, "say").map(|(n, _)| n), Some("say".to_string()));
    }

    #[test]
    fn verbs_list_deduplicates_on_add_and_removes_cleanly_on_deadmin() {
        let mut vm = vm_for(r#"
/client/proc/__avd_deadmin()
    set name = "卸任管理员"
    set category = "Admin"
    return "deadmin"

/client/proc/__avd_ban()
    set name = "封禁面板"
    set category = "Admin"
    return "ban"

/client/proc/readmin()
    set name = "重新担任管理员"
    set category = "Admin"
    return "readmin"

/client/proc/test_double_add_then_single_remove()
    // Simulate client/New(): associate() adds admin verbs, then line 585 calls add_admin_verbs() a second time.
    var/list/admin_verbs = list(/client/proc/__avd_deadmin, /client/proc/__avd_ban)
    verbs += admin_verbs
    verbs += admin_verbs
    verbs.Add(/client/proc/__avd_deadmin)
    verbs.Insert(1, /client/proc/__avd_ban)
    var/count_after_double_add = length(verbs)
    // Simulate deadmin / auto_deadmin_on_ready_or_latejoin(): single removal pass.
    verbs -= /client/proc/__avd_deadmin
    verbs -= list(/client/proc/__avd_ban)
    verbs += /client/proc/readmin
    return list(count_after_double_add, length(verbs), (/client/proc/__avd_deadmin in verbs), (/client/proc/__avd_ban in verbs), (/client/proc/readmin in verbs))

/client/proc/test_assign_and_remove_dedup()
    verbs = list(/client/proc/__avd_deadmin, /client/proc/__avd_deadmin, /client/proc/__avd_ban)
    var/after_assign = length(verbs)
    verbs.Remove(/client/proc/__avd_deadmin)
    return list(after_assign, length(verbs), (/client/proc/__avd_deadmin in verbs))
"#);
        let client_ty = vm.find_type("/client").unwrap();
        let client = vm.instantiate(client_ty).unwrap();

        let res = vm.call_proc(Value::Ref(client), "test_double_add_then_single_remove", Vec::new(), Value::Null).unwrap();
        let Value::List(out) = res else { panic!("expected list") };
        let items = out.borrow().items.to_vec();
        assert_eq!(items[0].as_num(), Some(2.0), "double += / Add / Insert on client.verbs must not duplicate entries");
        assert_eq!(items[1].as_num(), Some(1.0), "single -= must leave only readmin");
        assert_eq!(items[2].as_num(), Some(0.0), "__avd_deadmin must be completely removed after one -=");
        assert_eq!(items[3].as_num(), Some(0.0), "__avd_ban must be completely removed after one -=");
        assert_eq!(items[4].as_num(), Some(1.0), "readmin must remain present");

        // Command dispatch must no longer find the removed deadmin verb, preventing non-admin dynamic invoke crashes.
        assert_eq!(vm.find_object_verb(client, "卸任管理员"), None);
        assert_eq!(vm.find_object_verb(client, "封禁面板"), None);
        assert_eq!(vm.find_object_verb(client, "重新担任管理员").map(|(n, _)| n), Some("readmin".to_string()));

        // Assignment `C.verbs = list(A, A, B)` also deduplicates and preserves set semantics on subsequent .Remove().
        let res2 = vm.call_proc(Value::Ref(client), "test_assign_and_remove_dedup", Vec::new(), Value::Null).unwrap();
        let Value::List(out2) = res2 else { panic!("expected list") };
        let items2 = out2.borrow().items.to_vec();
        assert_eq!(items2[0].as_num(), Some(2.0));
        assert_eq!(items2[1].as_num(), Some(1.0));
        assert_eq!(items2[2].as_num(), Some(0.0));

        // Assigning non-proc values to client.verbs rejects them without clobbering existing verbs.
        let invalid_err = vm
            .set_var(&Value::Ref(client), "verbs", Value::list(vec![Value::str("bad")]))
            .unwrap_err();
        assert_eq!(invalid_err.msg, "wrong type of value for list");
        assert_eq!(vm.find_object_verb(client, "封禁面板").map(|(n, _)| n), Some("__avd_ban".to_string()));
    }

    #[test]
    fn verb_settings_reads_hot_proc_chains_and_verbs_list_prepends() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("verbs_hot.dme");
        std::fs::write(&dme, r#"
/obj/v
    verb/first_v()
        set name = "Initial"
        return "first"
    verb/second_v()
        set name = "Initial"
        return "second"
/obj/e1/verb/ev1()
    return "e1"
/obj/e2/verb/ev2()
    return "e2"
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let v_ty = vm.find_type("/obj/v").unwrap();
        let obj = vm.instantiate(v_ty).unwrap();
        let Value::List(list) = vm.get_var(&Value::Ref(obj), "verbs").unwrap() else {
            panic!("expected verbs list");
        };
        // Initial order is newest declaration first (second_v before first_v).
        let names = |vm: &Vm, l: &ListRef| -> Vec<String> {
            l.borrow().items.iter().map(|v| vm.flat(v).to_string()).collect()
        };
        assert_eq!(names(&vm, &list), vec!["/obj/v/verb/second_v", "/obj/v/verb/first_v"]);

        // Re-adding a removed own verb prepends it to the front.
        let first_ref = vm.declared_proc_ref(Some(v_ty), "first_v");
        vm.verb_list_remove_all(&list, &first_ref);
        vm.verb_list_add_unique(&list, &first_ref).unwrap();
        assert_eq!(names(&vm, &list), vec!["/obj/v/verb/first_v", "/obj/v/verb/second_v"]);

        // Insert(1, e1) then Insert(1, e2) leaves e2 at index 0, e1 at index 1.
        let e1 = vm.declared_proc_ref(Some(vm.find_type("/obj/e1").unwrap()), "ev1");
        let e2 = vm.declared_proc_ref(Some(vm.find_type("/obj/e2").unwrap()), "ev2");
        vm.verb_list_insert_unique(&list, 0, &[e1]).unwrap();
        vm.verb_list_insert_unique(&list, 0, &[e2]).unwrap();
        assert_eq!(
            names(&vm, &list),
            vec!["/obj/e2/verb/ev2", "/obj/e1/verb/ev1", "/obj/v/verb/first_v", "/obj/v/verb/second_v"]
        );

        // Hot-reloaded proc chain settings are picked up by verb_settings().
        let hot_dme = dir.path().join("verbs_hot2.dme");
        std::fs::write(&hot_dme, r#"
/obj/v
    proc/hot_added()
        set name = "Hot Verb Label"
        set desc = "Fresh Desc"
        set category = "HotCat"
        return "hot"
"#).unwrap();
        let (_ctx2, tree2, _) = crate::load(&hot_dme, false, None).unwrap();
        let v2 = tree2.find("/obj/v").unwrap();
        let hot_proc = v2.procs.get("hot_added").unwrap();
        let hot_vals = hot_proc.value.clone();
        let mut affected_types = HashSet::default();
        let mut affected_names = HashSet::default();
        affected_types.insert(v_ty);
        affected_names.insert(
            vm.install_proc_chain(HotProcChainPatch {
                target: crate::interp::HotTypeTarget::Boot(v_ty),
                name: "hot_added".into(),
                values: hot_vals,
                declaration: hot_proc.declaration.as_deref().map(HotProcDecl::from),
            })
            .unwrap(),
        );
        vm.invalidate_structural_procs(&affected_types, &affected_names);

        let settings = vm.verb_settings(v_ty, "hot_added");
        assert_eq!(settings.display.as_deref(), Some("Hot Verb Label"));
        assert_eq!(settings.desc.as_deref(), Some("Fresh Desc"));
        assert_eq!(settings.category.as_deref(), Some("HotCat"));
    }

    #[test]
    fn verbs_list_takes_only_procs_and_verbs() {
        let code = r#"
/obj/a/verb/own()
/obj/b/verb/ext()
/obj/b/proc/ext_p()
/obj/a/proc/add(value)
    try
        verbs += value
    catch(var/exception/e)
        return "[e.name] [length(verbs)]"
    return length(verbs)
"#;
        for compiled in [true, false] {
            let mut vm = vm_for(code);
            vm.vm_enabled = compiled;
            let ty = vm.find_type("/obj/a").unwrap();
            let ext = vm.find_type("/obj/b").unwrap();
            let [verb, plain] = ["ext", "ext_p"].map(|name| vm.declared_proc_ref(Some(ext), name));
            let wrong = Value::str("nope");
            for (value, expected) in [
                (verb.clone(), "2"),
                (Value::list(vec![verb.clone(), plain.clone()]), "3"),
                (Value::list(vec![verb.clone(), wrong.clone(), plain.clone()]), "wrong type of value for list 2"),
                (wrong.clone(), "wrong type of value for list 1"),
                (Value::Num(5.0), "wrong type of value for list 1"),
                (Value::Path(ty), "wrong type of value for list 1"),
                (Value::Null, "wrong type of value for list 1"),
            ] {
                let obj = vm.instantiate(ty).unwrap();
                let result = vm.call_proc(Value::Ref(obj), "add", vec![(None, value)], Value::Null).unwrap();
                assert_eq!(&*vm.flat(&result), expected, "compiled {compiled}");
            }
        }
    }

    #[test]
    fn a_connected_client_gets_its_verb_list_again_when_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("test.dme");
        std::fs::write(&dme, r#"
/mob/verb/walk()
/mob/verb/secret()
    set hidden = 1
/client/verb/chat()
/client/proc/admin()
/mob/proc/fly()
/mob/proc/change(step)
    switch(step)
        if("add")
            verbs += /mob/proc/fly
        if("remove")
            verbs -= .verb/walk
        if("client add")
            client.verbs += /client/proc/admin
        if("client remove")
            client.verbs -= /client/verb/chat
        if("read")
            return length(verbs) + length(client.verbs)
        if("add and remove")
            verbs += /mob/verb/walk
            verbs -= /mob/verb/walk
        if("hidden")
            verbs -= /mob/verb/secret
        if("insert")
            verbs.Insert(1, /mob/verb/walk)
        if("len cut")
            verbs.len = 1
        if("alias add")
            var/list/V = verbs
            V += /mob/proc/fly
        if("client assign")
            client.verbs = list(/client/proc/admin, /client/verb/chat)
        if("cut")
            verbs.Cut()
        if("switch")
            client.mob = new /mob
"#).unwrap();
        for compiled in [true, false] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = compiled;
            vm.boot(&[]).unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            let login = crate::net::Login {
                key: "Tester".into(), locale: "en".into(), address: "127.0.0.1".into(),
                token: String::new(), cid: String::new(), view_delta: false,
            };
            let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
            let lists = || -> Vec<String> {
                rx.try_iter()
                    .filter_map(|msg: String| serde_json::from_str::<serde_json::Value>(&msg).ok())
                    .filter(|msg| msg["t"] == "verbs")
                    .map(|msg| msg["list"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" "))
                    .collect()
            };
            vm.tick();
            assert_eq!(lists(), ["chat walk"], "compiled {compiled}");
            for (step, sent) in [
                ("read", None),
                ("add", Some("chat fly walk")),
                ("remove", Some("chat fly")),
                ("client add", Some("admin chat fly")),
                ("client remove", Some("admin fly")),
                ("add and remove", None),
                ("hidden", None),
                ("insert", Some("admin fly walk")),
                ("len cut", Some("admin walk")),
                ("alias add", Some("admin fly walk")),
                ("client assign", Some("admin chat fly walk")),
                ("cut", Some("admin chat")),
                ("switch", Some("admin chat walk")),
            ] {
                let mob = vm.client_mob(client).unwrap();
                vm.call_proc(Value::Ref(mob), "change", vec![(None, Value::str(step))], Value::Null).unwrap();
                vm.tick();
                vm.tick();
                assert_eq!(lists(), Vec::from_iter(sent), "{step}, compiled {compiled}");
            }
        }
    }

    #[test]
    fn losing_client_mob_clears_stale_mob_verbs_and_syncs_client_verbs() {
        let mut vm = vm_for(r#"
/mob/verb/walk()
/client/verb/chat()
/client/proc/admin()
"#);
        let (tx, rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "Detached".into(), locale: "en".into(), address: "127.0.0.1".into(),
            token: String::new(), cid: String::new(), view_delta: false,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let lists = || -> Vec<String> {
            rx.try_iter()
                .filter_map(|msg: String| serde_json::from_str::<serde_json::Value>(&msg).ok())
                .filter(|msg| msg["t"] == "verbs")
                .map(|msg| msg["list"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" "))
                .collect()
        };
        vm.tick();
        assert_eq!(lists(), ["chat walk"]);

        // Unlink and delete the mob while keeping the client connected: client_mob(client) becomes None.
        let old_mob = vm.client_mob(client).unwrap();
        vm.set_var(&Value::Ref(client), "mob", Value::Null).unwrap();
        vm.delete(old_mob).unwrap();
        assert!(vm.client_mob(client).is_none());
        vm.tick();
        vm.tick();
        assert_eq!(lists(), ["chat"]);

        // Client verbs continue to sync while client.mob is None.
        let Value::List(client_verbs) = vm.get_var(&Value::Ref(client), "verbs").unwrap() else {
            panic!("expected client verbs list");
        };
        let admin_ref = vm.declared_proc_ref(Some(vm.find_type("/client").unwrap()), "admin");
        vm.verb_list_add_unique(&client_verbs, &admin_ref).unwrap();
        vm.tick();
        vm.tick();
        assert_eq!(lists(), ["admin chat"]);

        // Reattaching a mob brings mob verbs back.
        let new_mob = vm.instantiate(vm.find_type("/mob").unwrap()).unwrap();
        vm.set_var(&Value::Ref(client), "mob", Value::Ref(new_mob)).unwrap();
        vm.tick();
        vm.tick();
        assert_eq!(lists(), ["admin chat walk"]);
    }

    #[test]
    fn send_verbs_skips_native_clients() {
        let mut vm = vm_for(r#"
/mob/verb/walk()
/client/verb/chat()
"#);
        let (tx, rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "Native".into(), locale: "en".into(), address: "127.0.0.1".into(),
            token: String::new(), cid: String::new(), view_delta: false,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_native_channel(tx));
        rx.try_iter().for_each(drop);
        vm.send_verbs(client);
        let json_verbs = rx
            .try_iter()
            .filter(|payload| matches!(payload, crate::net::WsPayload::Json(s) if s.contains("\"t\":\"verbs\"")))
            .count();
        assert_eq!(json_verbs, 0);
        assert!(vm.clients[&client].sent_verbs.names.is_empty());
    }
}
