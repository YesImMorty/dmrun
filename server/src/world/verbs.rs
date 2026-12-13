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
    pub(super) invisibility: i16,
    pub instant: bool,
    pub popup_menu: bool,
    pub(super) source: Option<super::context_menu::Scope>,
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

impl Vm {
    fn parse_verb_settings(&self, owner: NodeIndex, name: &str) -> VerbSettings {
        let mut settings = self.ty(owner).parent_type_index()
            .and_then(|parent| self.find_proc(parent, name))
            .map(|(parent, _)| (*self.verb_settings(parent, name)).clone())
            .unwrap_or_default();
        let Some(proc) = self.ty(owner).procs.get(name) else { return settings };
        let statements = proc.value.iter().filter_map(|v| self.active_proc(v).code.as_ref()).flat_map(|code| code.iter());
        for st in statements {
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
        settings
    }

    /// Cached verb `set` metadata per declaring type and proc name.
    pub(crate) fn verb_settings(&self, owner: NodeIndex, name: &str) -> Rc<VerbSettings> {
        if let Some(cached) = self.caches.verb_settings.borrow().get(&owner).and_then(|m| m.get(name)).cloned() {
            return cached;
        }
        let parsed = Rc::new(self.parse_verb_settings(owner, name));
        if let Some((static_name, _)) = self.ty(owner).procs.get_key_value(name) {
            self.caches
                .verb_settings
                .borrow_mut()
                .entry(owner)
                .or_default()
                .insert(static_name.as_str(), parsed.clone());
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
        if let Some((static_name, _)) = self.ty(owner).procs.get_key_value(name) {
            self.caches
                .resolved_verbs
                .borrow_mut()
                .entry(ty)
                .or_default()
                .insert(static_name.as_str(), (owner, settings.clone()));
        }
        (owner, settings)
    }

    /// Cached declared verbs for a DM type in inheritance order (most derived first).
    pub(crate) fn type_verbs(&self, ty: NodeIndex) -> Rc<Vec<CachedVerb>> {
        if let Some(cached) = self.caches.type_verbs.borrow().get(&ty).cloned() {
            return cached;
        }
        let mut out: Vec<CachedVerb> = Vec::new();
        let mut seen: HashSet<&'static str> = HashSet::default();
        let mut cur = Some(ty);
        while let Some(t) = cur {
            for (name, p) in &self.ty(t).procs {
                if p.declaration.as_ref().is_some_and(|d| d.kind == dm::ast::ProcDeclKind::Verb)
                    && seen.insert(name.as_str())
                {
                    let settings = self.verb_settings(t, name.as_str());
                    out.push(CachedVerb {
                        name: name.as_str(),
                        owner: t,
                        name_norm: norm_verb_name(name.as_str()).into_boxed_str(),
                        settings,
                    });
                }
            }
            cur = self.ty(t).parent_type_index();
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
                        if !pr.name.is_empty() {
                            let (owner, _) = self.resolve_verb_entry(t, &pr.name);
                            if seen.insert((pr.name.as_ref(), owner)) {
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
    pub(super) fn find_object_verb(&self, holder: ObjId, command: &str) -> Option<(String, NodeIndex)> {
        let obj = self.obj(holder)?;
        let want = norm_verb_name(command);
        if let Some(Value::List(l)) = obj.vars.get_sym(crate::interp::sym::VERBS) {
            for item in &l.borrow().items {
                let Value::ProcRef(pr) = item else { continue };
                let Some(t) = pr.ty else { continue };
                if pr.name.is_empty() {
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

    pub(crate) fn send_verbs(&self, client: ObjId) {
        let Some(mob) = self.client_mob(client) else { return };
        let Some(obj) = self.obj(mob) else { return };
        let mut names: Vec<String> = if let Some(Value::List(l)) = obj.vars.get_sym(crate::interp::sym::VERBS) {
            let mut out: Vec<String> = Vec::new();
            for item in &l.borrow().items {
                let Value::ProcRef(pr) = item else { continue };
                let Some(t) = pr.ty else { continue };
                if pr.name.is_empty() {
                    continue;
                }
                let (owner, settings) = self.resolve_verb_entry(t, &pr.name);
                if !settings.hidden && !out.iter().any(|n| n == &*pr.name) {
                    let _ = owner;
                    out.push(pr.name.to_string());
                }
            }
            out
        } else {
            self.type_verbs(obj.ty)
                .iter()
                .filter(|v| !v.settings.hidden)
                .map(|v| v.name.to_owned())
                .collect()
        };
        names.sort();
        self.send(client, json!({ "t": "verbs", "list": names }));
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
}
