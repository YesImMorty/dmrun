//! Browser map popup menus. Rebuild eligibility on selection because objects,
//! sight, inventory and dynamically granted verbs can change while a menu is open.
use crate::fast::{HashMap, HashSet};
use crate::interp::{sym, Frame, Kind, RtResult, Vm};
use crate::value::{ObjId, Value};
use crate::world::view::QueryBox;
use dm::ast::{Expression, Follow, InputType, Parameter, SettingMode, Term};
use dm::objtree::NodeIndex;
use serde_json::{json, Value as Json};

/// Optional `/world/proc/<name>(atom/target, current_name, locale)` hook invoked
/// on demand by right-click context menus when a target's display name is not
/// satisfied by a static `i18n/<locale>.json` `names`/`text` entry (for example
/// runtime-renamed or area-prefixed atoms where `name != initial(name)`).
pub(crate) const LOCALIZE_DISPLAY_NAME_PROC: &str = "dmrun_localize_display_name";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Scope {
    Client,
    User,
    Inventory,
    Location,
    LocationContents,
    Group,
    World,
    Nearby { distance: Option<i32>, others: bool, sight: bool },
    Unsupported,
}

impl Scope {
    pub fn parse(value: &Expression, mode: SettingMode) -> Self {
        let Expression::Base { term, follow } = value else { return Self::Unsupported };
        let field = match follow.as_ref() {
            [] => "",
            [field] => match &field.elem {
                Follow::Field(_, key) => key.as_str(),
                _ => return Self::Unsupported,
            },
            [first, second] => match (&first.elem, &second.elem) {
                (Follow::Field(_, k1), Follow::Field(_, k2)) if k1 == "loc" && k2 == "contents" => "loc.contents",
                _ => return Self::Unsupported,
            },
            _ => return Self::Unsupported,
        };
        match &term.elem {
            Term::Ident(base) => match (base.as_str(), field, mode) {
                ("usr", "", SettingMode::Assign) => Self::User,
                ("usr", "" | "contents", _) => Self::Inventory,
                ("usr", "loc.contents", _) => Self::LocationContents,
                ("usr", "loc", SettingMode::In) => Self::LocationContents,
                ("usr", "loc", _) => Self::Location,
                ("usr", "group", _) => Self::Group,
                ("world", "" | "contents", _) => Self::World,
                _ => Self::Unsupported,
            },
            Term::Call(name, args)
                if field.is_empty() && matches!(name.as_str(), "view" | "oview" | "range" | "orange") =>
            {
                let distance = match args.as_ref() {
                    [] => None,
                    [Expression::Base { term, follow }] if follow.is_empty() => match term.elem {
                        Term::Int(n) => Some(n),
                        _ => return Self::Unsupported,
                    },
                    _ => return Self::Unsupported,
                };
                Self::Nearby { distance, others: name.starts_with('o'), sight: name.ends_with("view") }
            }
            _ => Self::Unsupported,
        }
    }

    pub(super) fn default_for(kind: Kind) -> Self {
        match kind {
            Kind::Client => Self::Client,
            Kind::Mob => Self::User,
            Kind::Area | Kind::Turf => Self::Nearby { distance: Some(0), others: false, sight: true },
            _ => Self::Inventory,
        }
    }
}

struct Menu<'a> {
    vm: &'a Vm,
    client: ObjId,
    mob: ObjId,
    world: HashSet<ObjId>,
    screen: HashSet<ObjId>,
    ranges: HashMap<Scope, HashSet<ObjId>>,
}

struct Verb {
    holder: ObjId,
    owner: NodeIndex,
    name: String,
    display: String,
    category: String,
    argument: Option<ObjId>,
}

impl<'a> Menu<'a> {
    fn new(vm: &'a Vm, client: ObjId, mob: ObjId) -> Self {
        let world = match vm.client_map(client) {
            Some(map) if map.eye == mob => {
                let sight: HashSet<_> =
                    vm.atoms_in_view(mob, QueryBox::around(map.extent.0, map.extent.1), false, false, true).into_iter().collect();
                // DM view() includes the viewer's inventory; only map rows or
                // an explicitly displayed HUD child can supply a mouse target.
                map.atoms
                    .into_iter()
                    .filter(|id| sight.contains(id) || vm.view_contains(client, *id))
                    .collect()
            }
            Some(map) => map.atoms.into_iter().collect(),
            None => HashSet::default(),
        };
        let screen = vm.client_screen(client).into_iter().collect();
        Self { vm, client, mob, world, screen, ranges: HashMap::default() }
    }

    fn visible(&self, id: ObjId) -> bool {
        let vm = self.vm;
        let Some(obj) = vm.obj(id) else { return false };
        if !obj.kind.is_atom() || !vm.visible_to(self.mob, id) {
            return false;
        }
        if id == self.mob {
            return true;
        }
        let on_screen = |cand| {
            vm.visible_to(self.mob, cand)
                && self.screen.contains(&cand)
                && vm.obj(cand).is_some_and(|o| {
                    matches!(o.vars.get_sym(sym::SCREEN_LOC), Some(Value::Text(loc)) if !loc.is_empty())
                })
        };
        let root_visible = |id| {
            if !vm.visible_to(self.mob, id) {
                return false;
            }
            on_screen(id)
                || (self.world.contains(&id) && vm.view_contains(self.client, id))
                || vm.published_image_anchor(self.client, id).is_some_and(|anchor| {
                    vm.visible_to(self.mob, anchor)
                        && (self.world.contains(&anchor)
                            || on_screen(anchor)
                            || vm.mouse_visual_root(anchor, crate::appearance::MAX_DEPTH, &on_screen).is_some())
                })
        };
        if root_visible(id) {
            return true;
        }
        if (obj.kind.is_movable() || obj.kind == Kind::Turf)
            && vm.vis_locs_lists.contains_key(&id)
            && vm.mouse_visual_root(id, crate::appearance::MAX_DEPTH, &root_visible).is_some()
        {
            return true;
        }
        obj.kind.is_movable()
            && obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0) <= 0.0
            && obj.loc.is_some_and(|turf_id| {
                vm.obj(turf_id).is_some_and(|t| t.kind == Kind::Turf && vm.grid.get(&t.xyz) == Some(&turf_id))
                    && vm.vis_locs_lists.contains_key(&turf_id)
                    && vm.mouse_visual_root(turf_id, crate::appearance::MAX_DEPTH, &root_visible).is_some()
            })
    }

    fn allows(&mut self, scope: Scope, id: ObjId) -> bool {
        let vm = self.vm;
        let loc = vm.obj(id).and_then(|obj| obj.loc);
        let user_loc = vm.obj(self.mob).and_then(|obj| obj.loc);
        match scope {
            Scope::User => id == self.mob,
            Scope::Client => id == self.client,
            Scope::Inventory => loc == Some(self.mob),
            Scope::Location => Some(id) == user_loc,
            Scope::LocationContents => user_loc.is_some() && loc == user_loc,
            Scope::Group => vm.obj(self.mob).and_then(|m| m.vars.get(&vm.syms, "group")).is_some_and(
                |v| matches!(v, Value::List(l) if l.borrow().items.iter().any(|v| v.as_ref() == Some(id))),
            ),
            Scope::World => vm.obj(id).is_some_and(|obj| obj.kind.is_atom()),
            Scope::Nearby { distance, others, sight } => self
                .ranges
                .entry(scope)
                .or_insert_with(|| {
                    let area = distance
                        .map(|d| {
                            let d = d.clamp(-1, QueryBox::MAX_SIDE);
                            QueryBox::sized(2 * d + 1, 2 * d + 1)
                        })
                        .unwrap_or_else(|| vm.default_query_box(None));
                    vm.atoms_in_view(self.mob, area, false, others, sight).into_iter().collect()
                })
                .contains(&id),
            Scope::Unsupported => false,
        }
    }

    fn argument_type_matches(&self, param: &Parameter, id: ObjId) -> bool {
        self.vm.argument_type_matches(param, id)
    }

    fn argument_matches(&mut self, param: &Parameter, id: ObjId) -> bool {
        if !self.argument_type_matches(param, id) {
            return false;
        }
        let Some(scope) = parameter_scope(param) else { return false };
        self.allows(scope, id)
    }

    fn verbs(&mut self, target: ObjId) -> Vec<Verb> {
        let mut result = Vec::new();
        let sight = self
            .vm
            .obj(self.mob)
            .and_then(|m| m.vars.get_sym(sym::SEE_INVISIBLE))
            .and_then(Value::as_num)
            .unwrap_or(0.0);
        for holder in
            std::iter::once(target).chain((target != self.mob).then_some(self.mob)).chain([self.client])
        {
            let Some(obj) = self.vm.obj(holder) else { continue };
            for (name, declared) in self.vm.object_verbs(holder) {
                let ty = if self.vm.is_subtype(obj.ty, declared) { obj.ty } else { declared };
                let Some((owner, index)) = self.vm.find_proc(ty, &name) else { continue };
                let settings = self.vm.verb_settings(owner, &name);
                if settings.hidden
                    || !settings.popup_menu
                    || f32::from(settings.invisibility) > sight
                    || !self.allows(settings.source.unwrap_or(Scope::default_for(obj.kind)), holder)
                {
                    continue;
                }
                let Some(proc_val) = self.vm.active_proc_at(owner, index, &name) else { continue };
                let params = &proc_val.parameters;
                let argument = match params.as_ref() {
                    [first, ..]
                        if (holder == self.mob || holder == self.client)
                            && self.argument_matches(first, target) =>
                    {
                        Some(target)
                    }
                    _ if holder == target => None,
                    _ => continue,
                };
                result.push(Verb {
                    holder,
                    owner,
                    display: settings.display.clone().unwrap_or_else(|| name.replace('_', " ")),
                    category: settings.category.clone().unwrap_or_default(),
                    name,
                    argument,
                });
            }
        }
        result.sort_by(|a, b| {
            (&a.category, &a.display, a.holder.0).cmp(&(&b.category, &b.display, b.holder.0))
        });
        result
    }
}

/// Which verbs of an atom a mob may call with that atom as src.
pub(super) struct VerbAccess<'a> {
    menu: Menu<'a>,
    sight: f32,
}

impl<'a> VerbAccess<'a> {
    pub fn new(vm: &'a Vm, client: ObjId, mob: ObjId) -> Self {
        let sight = vm.obj(mob).and_then(|m| m.vars.get_sym(sym::SEE_INVISIBLE)).and_then(Value::as_num).unwrap_or(0.0);
        let menu = Menu { vm, client, mob, world: HashSet::default(), screen: HashSet::default(), ranges: HashMap::default() };
        Self { menu, sight }
    }

    pub fn has_verb(&mut self, holder: ObjId, name: &str, declared: NodeIndex) -> bool {
        self.menu.vm.object_verbs(holder).iter().any(|(n, o)| {
            n == name && self.menu.vm.resolve_verb_owner(holder, n, *o) == Some(declared)
        }) && self.allows(holder, name, declared)
    }

    fn allows(&mut self, holder: ObjId, name: &str, declared: NodeIndex) -> bool {
        let vm = self.menu.vm;
        let Some(obj) = vm.obj(holder) else { return false };
        let Some(owner) = vm.resolve_verb_owner(holder, name, declared) else { return false };
        let settings = vm.verb_settings(owner, name);
        !settings.hidden
            && f32::from(settings.invisibility) <= self.sight
            && self.menu.allows(settings.source.unwrap_or(Scope::default_for(obj.kind)), holder)
    }
}

impl Vm {
    pub(super) fn resolve_verb_owner(&self, holder: ObjId, name: &str, declared: NodeIndex) -> Option<NodeIndex> {
        let obj = self.obj(holder)?;
        let ty = if self.is_subtype(obj.ty, declared) { obj.ty } else { declared };
        self.find_proc(ty, name).map(|(owner, _)| owner)
    }

    /// Verbs another atom offers, most derived first. Distance is left out: the client checks it from
    /// the verb definition, and the server again on the call.
    pub(super) fn advertised_verbs(&self, holder: ObjId, sight: f32) -> Vec<(String, NodeIndex)> {
        let Some(kind) = self.obj(holder).map(|o| o.kind).filter(|k| k.is_atom()) else { return Vec::new() };
        self.object_verbs(holder).into_iter().filter_map(|(name, declared)| {
            let owner = self.resolve_verb_owner(holder, &name, declared)?;
            let settings = self.verb_settings(owner, &name);
            (!settings.hidden
                && f32::from(settings.invisibility) <= sight
                && !matches!(settings.source.unwrap_or(Scope::default_for(kind)), Scope::User | Scope::Client))
                .then_some((name, owner))
        }).collect()
    }

    pub(crate) fn popup_menus_enabled(&self, client: ObjId) -> bool {
        self.obj(client).and_then(|c| c.vars.get_sym(sym::SHOW_POPUP_MENUS)).is_none_or(Value::truthy)
    }

    pub(crate) fn has_localize_display_name_hook(&self) -> bool {
        let Some(world_ty) = self.obj(self.world).map(|o| o.ty) else { return false };
        self.find_proc(world_ty, LOCALIZE_DISPLAY_NAME_PROC).is_some_and(|(owner, idx)| {
            self.active_proc_at(owner, idx, LOCALIZE_DISPLAY_NAME_PROC)
                .is_some_and(|pv| pv.code.is_some() || !pv.location.is_builtins())
        })
    }

    fn resolve_context_target_name(
        &mut self,
        target: ObjId,
        client: ObjId,
        locale: &str,
        has_hook: bool,
    ) -> String {
        let (raw_val, static_hit) = {
            let Some(obj) = self.obj(target) else { return String::new() };
            let raw_val = obj.vars.get_sym(sym::NAME).cloned().unwrap_or(Value::Null);
            let raw_str = match &raw_val {
                Value::Text(text) => text.as_str(),
                _ => "",
            };
            let is_initial = raw_str == obj.initial_name.as_str();
            let static_hit = is_initial
                && self
                    .catalog_for(client)
                    .is_some_and(|cat| cat.has_static_name(self.type_path(obj.ty), raw_str));
            (raw_val, static_hit)
        };
        if static_hit || !has_hook || locale.is_empty() || locale == "en" {
            return self.view_name(target, self.catalog_for(client)).into_owned();
        }
        let prev_budget = self.budget;
        self.budget = 0;
        let roots = crate::gc::TemporaryRoots::new(self);
        let locale_val = Value::str(locale);
        let run_res = self.run_task(move |vm| {
            let world = Value::Ref(vm.world);
            vm.call_proc(
                world,
                LOCALIZE_DISPLAY_NAME_PROC,
                vec![
                    (None, Value::Ref(target)),
                    (None, raw_val),
                    (None, locale_val),
                ],
                Value::Null,
            )
        });
        drop(roots);
        self.budget = prev_budget;
        if let Some(Ok(Value::Text(text))) = run_res {
            let stripped = crate::i18n::strip_display_markers(text.as_str());
            if !stripped.is_empty() {
                return stripped.into_owned();
            }
        }
        self.view_name(target, self.catalog_for(client)).into_owned()
    }

    pub(super) fn send_context_menu(&mut self, client: ObjId, mob: ObjId, id: ObjId, request: &Json) -> bool {
        struct PendingItem {
            target: ObjId,
            icon: Option<std::rc::Rc<str>>,
            state: Option<std::rc::Rc<str>>,
            verbs: Vec<Json>,
        }

        let (pending, accepted) = {
            let mut menu = Menu::new(self, client, mob);
            let mut ids = Vec::new();
            let mut accepted = false;
            if self.popup_menus_enabled(client) && (id.0 == 0 || menu.visible(id)) {
                if id.0 != 0 {
                    ids.push(id);
                    accepted = true;
                }
                let turf = if let Some(xy) = request["tile"].as_array().filter(|p| p.len() == 2) {
                    let center = self
                        .obj(client)
                        .and_then(|o| o.vars.get_sym(sym::EYE))
                        .and_then(Value::as_ref)
                        .unwrap_or(mob);
                    xy[0]
                        .as_i64()
                        .and_then(|x| i32::try_from(x).ok())
                        .zip(xy[1].as_i64().and_then(|y| i32::try_from(y).ok()))
                        .zip(self.coords(center))
                        .and_then(|((x, y), (_, _, z))| self.grid.get(&(x, y, z)).copied())
                } else if menu.screen.contains(&id) {
                    None
                } else {
                    self.turf_of(id)
                };
                if let Some(turf) = turf.filter(|t| menu.world.contains(t)) {
                    accepted = true;
                    let mut stack: Vec<_> = self
                        .obj(turf)
                        .unwrap()
                        .contents
                        .iter()
                        .chain(std::iter::once(turf))
                        .filter(|&a| a != id && menu.visible(a))
                        .collect();
                    let order = |id| {
                        let obj = self.obj(id).unwrap();
                        let number = |k| obj.vars.get_sym(k).and_then(Value::as_num).unwrap_or(0.0);
                        let layer = number(sym::LAYER);
                        (number(sym::PLANE), layer < 20000.0, layer)
                    };
                    stack.reverse();
                    stack.sort_by(|&a, &b| order(b).partial_cmp(&order(a)).unwrap_or(std::cmp::Ordering::Equal));
                    ids.extend(stack);
                }
            }
            let catalog = self.catalog_for(client);
            let mut pending = Vec::with_capacity(ids.len());
            for target in ids {
                let mut verbs: Vec<_> = menu
                    .verbs(target)
                    .into_iter()
                    .map(|v| {
                        let display = catalog
                            .map(|cat| cat.verb(self.type_path(v.owner), &v.name, &v.display))
                            .unwrap_or(v.display.as_str())
                            .to_owned();
                        let category = catalog
                            .map(|cat| cat.category(&v.category).into_owned())
                            .unwrap_or(v.category);
                        (v.holder.0, v.name, display, category)
                    })
                    .collect();
                if verbs.is_empty() {
                    continue;
                }
                if catalog.is_some() {
                    verbs.sort_by(|a, b| (&a.3, &a.2, a.0).cmp(&(&b.3, &b.2, b.0)));
                }
                let verbs = verbs
                    .into_iter()
                    .map(|(holder, proc_name, display, category)| {
                        json!({
                            "holder": holder, "proc": proc_name, "name": display, "cat": category
                        })
                    })
                    .collect();
                let vars = &self.obj(target).unwrap().vars;
                let icon = vars.get_sym(sym::ICON).map(|v| self.flat(v));
                let state = vars.get_sym(sym::ICON_STATE).map(|v| self.flat(v));
                pending.push(PendingItem { target, icon, state, verbs });
            }
            (pending, accepted)
        };

        let locale = self.clients.get(&client).map(|c| c.locale.clone()).unwrap_or_default();
        let has_hook = !locale.is_empty() && locale != "en" && self.has_localize_display_name_hook();
        let mut items = Vec::with_capacity(pending.len());
        for item in pending {
            let name = self.resolve_context_target_name(item.target, client, &locale, has_hook);
            items.push(json!({
                "id": item.target.0,
                "name": name,
                "icon": item.icon.as_deref(),
                "state": item.state.as_deref(),
                "verbs": item.verbs
            }));
        }
        self.send(
            client,
            json!({"t":"context_menu", "x":request["x"].as_i64(), "y":request["y"].as_i64(),
            "request": request["request"].as_u64(), "items":items}),
        );
        accepted
    }

    pub(super) fn invoke_context_verb(
        &mut self,
        client: ObjId,
        mob: ObjId,
        id: ObjId,
        name: &str,
        holder: Option<u64>,
    ) -> bool {
        let mut menu = Menu::new(self, client, mob);
        if !self.popup_menus_enabled(client) || !menu.visible(id) {
            return false;
        }
        let Some(v) = menu
            .verbs(id)
            .into_iter()
            .find(|v| v.name == name && holder.is_none_or(|h| h == u64::from(v.holder.0)))
        else {
            return false;
        };
        let Some((owner, index)) = self.find_proc(v.owner, &v.name) else { return false };
        let Some(proc_val) = self.active_proc_at(owner, index, &v.name) else { return false };
        let params = &proc_val.parameters;
        let args_len = usize::from(v.argument.is_some());
        let prompted = params.len() > args_len;
        if prompted
            && params[args_len..].iter().any(|p| can_prompt(p, true))
            && self.client_pending_prompts(client) > 0
        {
            return false;
        }
        if crate::replay_visual::capturing_inputs() {
            crate::replay_visual::record_input_verb(
                self.replay_tick_ms(),
                mob.0,
                &v.name,
                None,
                Some(id.0),
            );
        }
        self.top_level(move |vm| {
            let mut args: Vec<_> = v.argument.into_iter().map(Value::Ref).collect();
            let _roots = crate::gc::TemporaryRoots::new(vm);
            if prompted {
                let mut frame = Frame::new(Value::Ref(v.holder), Value::Ref(mob));
                if !vm.ask_arguments(&mut frame, params, &mut args, client, mob, &v.display, true)? {
                    return Ok(Value::Null);
                }
                let mut current = Menu::new(vm, client, mob);
                if vm.client_mob(client) != Some(mob)
                    || !current.visible(id)
                    || !vm.popup_menus_enabled(client)
                    || !current.verbs(id).iter().any(|entry| {
                        entry.holder == v.holder
                            && entry.owner == v.owner
                            && entry.name == v.name
                            && entry.argument == v.argument
                    })
                {
                    return Ok(Value::Null);
                }
            }
            vm.invoke_pos(owner, index, &v.name, Value::Ref(v.holder), Value::Ref(mob), &args)
        });
        true
    }

    pub(crate) fn verb_parameters(&self, owner: NodeIndex, name: &str) -> Option<&'static [Parameter]> {
        let (ty, index) = self.find_proc(owner, name)?;
        Some(&self.active_proc_at(ty, index, name)?.parameters)
    }

    pub(super) fn argument_type_matches(&self, param: &Parameter, id: ObjId) -> bool {
        let Some(obj) = self.obj(id) else { return false };
        let ty = obj.ty;
        let path = &param.var_type.type_path;
        if !path.is_empty()
            && !self.find_type(&format!("/{}", path.join("/"))).is_some_and(|p| self.is_subtype(ty, p))
        {
            return false;
        }
        let mask = param.input_type;
        if mask.is_some_and(|m| {
            !m.contains(InputType::ANYTHING) && !self.matches_input_type(&Value::Ref(id), m)
        }) || (mask.is_none() && path.is_empty() && param.in_list.is_none())
        {
            return false;
        }
        true
    }

    fn nearby_query_box(&self, distance: Option<i32>) -> QueryBox {
        distance
            .map(|d| {
                let d = d.clamp(-1, QueryBox::MAX_SIDE);
                QueryBox::sized(2 * d + 1, 2 * d + 1)
            })
            .unwrap_or_else(|| self.default_query_box(None))
    }

    fn collect_scope_candidates(
        &self,
        param: &Parameter,
        scope: Scope,
        client: ObjId,
        mob: ObjId,
    ) -> Vec<ObjId> {
        let mut out = Vec::new();
        match scope {
            Scope::User => {
                if self.argument_type_matches(param, mob) {
                    out.push(mob);
                }
            }
            Scope::Client => {
                if self.argument_type_matches(param, client) {
                    out.push(client);
                }
            }
            Scope::Inventory => {
                if let Some(m) = self.obj(mob) {
                    out.extend(m.contents.iter().filter(|&id| self.argument_type_matches(param, id)));
                }
            }
            Scope::Location => {
                if let Some(loc) = self.obj(mob).and_then(|m| m.loc) {
                    if self.argument_type_matches(param, loc) {
                        out.push(loc);
                    }
                }
            }
            Scope::LocationContents => {
                if let Some(loc) = self.obj(mob).and_then(|m| m.loc).and_then(|id| self.obj(id)) {
                    out.extend(loc.contents.iter().filter(|&id| self.argument_type_matches(param, id)));
                }
            }
            Scope::Group => {
                if let Some(Value::List(l)) = self.obj(mob).and_then(|m| m.vars.get(&self.syms, "group")) {
                    let mut seen = HashSet::default();
                    for id in l.borrow().items.iter().filter_map(Value::as_ref) {
                        if seen.insert(id) && self.argument_type_matches(param, id) {
                            out.push(id);
                        }
                    }
                }
            }
            Scope::World => {
                for &kind in world_kinds_for_param(param) {
                    if let Some(mask) = param.input_type {
                        if !mask.contains(InputType::ANYTHING) {
                            let kind_ok = match kind {
                                Kind::Mob => mask.contains(InputType::MOB),
                                Kind::Obj | Kind::Movable => mask.contains(InputType::OBJ),
                                Kind::Turf => mask.contains(InputType::TURF),
                                Kind::Area => mask.contains(InputType::AREA),
                                _ => false,
                            };
                            if !kind_ok {
                                continue;
                            }
                        }
                    }
                    out.extend(
                        self.world_by_kind[kind as usize]
                            .iter()
                            .filter(|&id| self.argument_type_matches(param, id)),
                    );
                }
            }
            Scope::Nearby { distance, others, sight: false } => {
                let area = self.nearby_query_box(distance);
                let mut seen = HashSet::default();
                for id in self.atoms_in_view(mob, area, false, others, false) {
                    if seen.insert(id) && self.argument_type_matches(param, id) {
                        out.push(id);
                    }
                }
            }
            Scope::Nearby { distance, others, sight: true } => {
                let mut menu = Menu::new(self, client, mob);
                let mut ids: Vec<_> = menu.world.union(&menu.screen).copied().collect();
                ids.sort_by_key(|id| id.0);
                out.extend(
                    ids.into_iter().filter(|&id| {
                        menu.visible(id) && self.argument_type_matches(param, id) && menu.allows(scope, id)
                    }),
                );
                if param_may_match_area(param) {
                    let area = self.nearby_query_box(distance);
                    let mut seen = HashSet::default();
                    for id in self.atoms_in_view(mob, area, false, others, true) {
                        if self.obj(id).is_some_and(|o| o.kind == Kind::Area)
                            && seen.insert(id)
                            && self.argument_type_matches(param, id)
                        {
                            out.push(id);
                        }
                    }
                }
            }
            Scope::Unsupported => {}
        }
        out
    }

    pub(super) fn validate_entity_argument(
        &self,
        param: &Parameter,
        client: ObjId,
        mob: ObjId,
        id: ObjId,
    ) -> bool {
        if !self.argument_type_matches(param, id) {
            return false;
        }
        let Some(scope) = parameter_scope(param) else { return false };
        match scope {
            Scope::User => id == mob,
            Scope::Client => id == client,
            Scope::Inventory => self.obj(id).and_then(|o| o.loc) == Some(mob),
            Scope::Location => self.obj(mob).and_then(|m| m.loc) == Some(id),
            Scope::LocationContents => {
                let user_loc = self.obj(mob).and_then(|m| m.loc);
                user_loc.is_some() && self.obj(id).and_then(|o| o.loc) == user_loc
            }
            Scope::Group => self.obj(mob).and_then(|m| m.vars.get(&self.syms, "group")).is_some_and(|v| {
                matches!(v, Value::List(l) if l.borrow().items.iter().any(|item| item.as_ref() == Some(id)))
            }),
            Scope::World => self.obj(id).is_some_and(|o| o.kind.is_atom()),
            Scope::Nearby { distance, others, sight: false } => {
                let area = self.nearby_query_box(distance);
                self.atoms_in_view(mob, area, false, others, false).contains(&id)
            }
            Scope::Nearby { distance, others, sight: true } => {
                if self.obj(id).is_some_and(|o| o.kind == Kind::Area) {
                    let area = self.nearby_query_box(distance);
                    self.atoms_in_view(mob, area, false, others, true).contains(&id)
                } else {
                    let mut menu = Menu::new(self, client, mob);
                    menu.visible(id) && menu.allows(scope, id)
                }
            }
            Scope::Unsupported => false,
        }
    }

    pub(super) fn validate_native_verb_in_lists(
        &mut self,
        client: ObjId,
        mob: ObjId,
        holder: ObjId,
        exec_owner: NodeIndex,
        verb_owner: NodeIndex,
        name: &str,
        is_atom_target: bool,
        args: &[(Option<String>, Value)],
    ) -> RtResult<bool> {
        let Some(params) = self.verb_parameters(exec_owner, name) else { return Ok(false) };
        if params.len() != args.len() {
            return Ok(false);
        }
        let mut frame = Frame::new(Value::Ref(holder), Value::Ref(mob));
        if !self.bind_listed_arguments(&mut frame, params, args)? {
            return Ok(false);
        }
        if self.client_mob(client) != Some(mob) {
            return Ok(false);
        }
        let still_allowed = if is_atom_target {
            VerbAccess::new(self, client, mob).has_verb(holder, name, verb_owner)
        } else {
            self.object_verbs(holder)
                .iter()
                .any(|(n, o)| n == name && self.resolve_verb_owner(holder, n, *o) == Some(exec_owner))
        };
        Ok(still_allowed)
    }

    /// Fills the frame with the arguments, false when one is not in the list its parameter names.
    pub(super) fn bind_listed_arguments(
        &mut self,
        frame: &mut Frame,
        params: &'static [Parameter],
        args: &[(Option<String>, Value)],
    ) -> RtResult<bool> {
        for (param, (_, val)) in params.iter().zip(args) {
            if let Some(expr) = param.in_list.as_deref().filter(|_| must_be_listed(param, val)) {
                let Value::List(list) = self.eval(frame, expr)? else {
                    return Ok(false);
                };
                let items = self.list_items_vec(&list);
                let matched = match val {
                    Value::Null => items.iter().any(|opt| matches!(opt, Value::Null)),
                    Value::Text(s) => {
                        let want = s.flat();
                        items.iter().any(|opt| matches!(opt, Value::Text(t) if t.flat().as_ref() == want.as_ref()))
                    }
                    Value::Num(n) => items.iter().any(|opt| matches!(opt, Value::Num(x) if *x == *n)),
                    Value::Ref(id) => items.iter().any(|opt| opt.as_ref() == Some(*id)),
                    _ => items.iter().any(|opt| opt.list_eq(val)),
                };
                if !matched {
                    return Ok(false);
                }
            }
            frame.insert_local(self.intern(&param.name), val.clone());
        }
        Ok(true)
    }

    pub(super) fn collect_param_options(
        &mut self,
        frame: &mut Frame,
        param: &'static Parameter,
        client: ObjId,
        mob: ObjId,
    ) -> RtResult<Option<Vec<Value>>> {
        let source = param.in_list.as_deref().map(|e| Scope::parse(e, SettingMode::In));
        if let Some(expr) = param.in_list.as_deref().filter(|_| source == Some(Scope::Unsupported)) {
            let Value::List(list) = self.eval(frame, expr)? else { return Ok(Some(Vec::new())) };
            return Ok(Some(
                self.list_items_vec(&list)
                    .into_iter()
                    .filter(|value| value.as_ref().is_none_or(|id| self.argument_type_matches(param, id)))
                    .collect(),
            ));
        }
        if let Some(scope) = parameter_scope(param) {
            return Ok(Some(
                self.collect_scope_candidates(param, scope, client, mob)
                    .into_iter()
                    .map(Value::Ref)
                    .collect(),
            ));
        }
        Ok(None)
    }

    fn resolve_supplied_argument(
        &mut self,
        frame: &mut Frame,
        param: &'static Parameter,
        raw: &str,
        client: ObjId,
        mob: ObjId,
    ) -> RtResult<Option<Value>> {
        if let Some(options) = self.collect_param_options(frame, param, client, mob)? {
            if let Some(matched) = options
                .iter()
                .find(|v| self.flat(v).as_ref() == raw)
                .or_else(|| options.iter().find(|v| self.flat(v).eq_ignore_ascii_case(raw)))
            {
                return Ok(Some(matched.clone()));
            }
            // If an entity parameter without an `in` list also accepts free text/num/anything
            // (e.g. `as mob|text`), fall back to parsing the supplied text before failing.
            if param.in_list.is_none() {
                if let Some(t) = param.input_type {
                    if t.contains(InputType::NUM) {
                        if let Some(n) = parse_finite_num(raw) {
                            return Ok(Some(Value::Num(n)));
                        }
                    }
                    if t.intersects(InputType::TEXT | InputType::MESSAGE | InputType::ANYTHING) {
                        return Ok(Some(Value::str(raw)));
                    }
                }
            }
            return Ok(accepts_null(param).then_some(Value::Null));
        }
        if is_pure_num(param) {
            return Ok(match parse_finite_num(raw) {
                Some(n) => Some(Value::Num(n)),
                None => accepts_null(param).then_some(Value::Null),
            });
        }
        if is_num_and_text(param) {
            return Ok(Some(match parse_finite_num(raw) {
                Some(n) => Value::Num(n),
                None => Value::str(raw),
            }));
        }
        Ok(Some(Value::str(raw)))
    }

    /// Resolve supplied command-line arguments and, when `ask` is true, prompt for
    /// any required missing ones. Returns `None` when a supplied argument is invalid,
    /// the player backed out, or the player no longer has the verb.
    pub(super) fn resolve_command_arguments(
        &mut self,
        client: ObjId,
        mob: ObjId,
        holder: ObjId,
        owner: NodeIndex,
        name: &str,
        raw_args: Vec<String>,
        ask: bool,
    ) -> RtResult<Option<Vec<Value>>> {
        let Some(params) = self.verb_parameters(owner, name) else { return Ok(None) };
        let title = self.verb_settings(owner, name).display.clone().unwrap_or_else(|| name.replace('_', " "));
        let mut frame = Frame::new(Value::Ref(holder), Value::Ref(mob));
        let mut args = Vec::with_capacity(params.len());
        let mut evaluated_expr = false;
        for (param, raw) in params.iter().zip(raw_args.iter()) {
            if param
                .in_list
                .as_deref()
                .is_some_and(|e| Scope::parse(e, SettingMode::In) == Scope::Unsupported)
            {
                evaluated_expr = true;
            }
            let Some(val) = self.resolve_supplied_argument(&mut frame, param, raw, client, mob)? else {
                return Ok(None);
            };
            self.gc_push_root(val.clone());
            frame.insert_local(self.intern(&param.name), val.clone());
            args.push(val);
        }
        if ask {
            let filled = self.ask_arguments(&mut frame, params, &mut args, client, mob, &title, false)?;
            let current = filled
                && self.client_mob(client) == Some(mob)
                && self.object_verbs(holder).iter().any(|(n, o)| n == name && *o == owner);
            return Ok(current.then_some(args));
        }
        for param in &params[args.len()..] {
            args.push(if accepts_null(param) { Value::Null } else { Value::str("") });
        }
        if evaluated_expr
            && (self.client_mob(client) != Some(mob)
                || !self.object_verbs(holder).iter().any(|(n, o)| n == name && *o == owner))
        {
            return Ok(None);
        }
        Ok(Some(args))
    }

    /// Ask the player for the arguments `args` lacks, for optional ones only on request.
    /// False when the player backed out or a pick is gone by the end.
    fn ask_arguments(
        &mut self,
        frame: &mut Frame,
        params: &'static [Parameter],
        args: &mut Vec<Value>,
        client: ObjId,
        mob: ObjId,
        title: &str,
        optional: bool,
    ) -> RtResult<bool> {
        for (i, param) in params.iter().enumerate() {
            let later_needs_frame =
                params[i + 1..].iter().any(|p| p.in_list.is_some() || p.default.is_some());
            if i == args.len() {
                let (arg_val, frame_val) = if !can_prompt(param, optional) {
                    let v = if accepts_null(param) { Value::Null } else { Value::str("") };
                    let fv = if let Some(default) = param.default.as_ref().filter(|_| later_needs_frame) {
                        self.eval(frame, default)?
                    } else {
                        v.clone()
                    };
                    (v, fv)
                } else if optional || !accepts_null(param) {
                    let Some(value) = self.context_argument(frame, param, client, mob, title)? else {
                        return Ok(false);
                    };
                    if matches!(value, Value::Null) && !accepts_null(param) {
                        return Ok(false);
                    }
                    (value.clone(), value)
                } else {
                    let fv = if let Some(default) = param.default.as_ref().filter(|_| later_needs_frame) {
                        self.eval(frame, default)?
                    } else {
                        Value::Null
                    };
                    (Value::Null, fv)
                };
                self.gc_push_root(arg_val.clone());
                if param.default.is_some() && later_needs_frame {
                    self.gc_push_root(frame_val.clone());
                }
                args.push(arg_val);
                frame.insert_local(self.intern(&param.name), frame_val);
            } else {
                frame.insert_local(self.intern(&param.name), args[i].clone());
            }
        }
        for (param, value) in params.iter().zip(&*args) {
            if matches!(value, Value::Null) {
                continue;
            }
            if let Some(expr) = param
                .in_list
                .as_deref()
                .filter(|e| Scope::parse(e, SettingMode::In) == Scope::Unsupported)
            {
                let Value::List(list) = self.eval(frame, expr)? else { return Ok(false) };
                if !self.list_items_vec(&list).iter().any(|entry| entry.dm_eq(value)) {
                    return Ok(false);
                }
                if let Some(arg) = value.as_ref() {
                    if !self.argument_type_matches(param, arg) {
                        return Ok(false);
                    }
                }
            } else if let Some(arg) = value.as_ref() {
                if !self.validate_entity_argument(param, client, mob, arg) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn context_argument(
        &mut self,
        frame: &mut Frame,
        param: &'static Parameter,
        client: ObjId,
        mob: ObjId,
        title: &str,
    ) -> RtResult<Option<Value>> {
        let message = Value::str(&param.name);
        let title = Value::str(title);
        let options = self.collect_param_options(frame, param, client, mob)?;
        let default = param
            .default
            .as_ref()
            .map(|e| self.eval(frame, e))
            .transpose()?
            .map(|v| self.flat(&v).to_string());
        // Backing out of a verb prompt always cancels the verb.
        let cancelable = true;
        let Some(options) = options else {
            let kind = if is_pure_num(param) {
                "num"
            } else if param.input_type.is_some_and(|t| t.contains(InputType::MESSAGE)) {
                "message"
            } else {
                "text"
            };
            let Some(answer) =
                self.prompt_optional(&Value::Ref(client), kind, &message, &title, &[], default, cancelable)?
            else {
                return Ok(None);
            };
            if is_num_and_text(param) {
                if let Value::Text(ref text) = answer {
                    if let Some(n) = parse_finite_num(&text.flat()) {
                        return Ok(Some(Value::Num(n)));
                    }
                }
            }
            return Ok(Some(answer));
        };
        if options.is_empty() {
            return Ok(Some(Value::Null));
        }
        for value in &options {
            self.gc_push_root(value.clone());
        }
        let labels: Vec<_> = options.iter().map(|v| self.flat(v).to_string()).collect();
        let Some(picked) =
            self.prompt_optional(&Value::Ref(client), "list", &message, &title, &labels, default, cancelable)?
        else {
            return Ok(None);
        };
        let label = self.flat(&picked);
        Ok(options.into_iter().zip(labels).find(|(_, s)| s == label.as_ref()).map(|(v, _)| v))
    }
}

/// May this argument be left out? A default value counts as `null` in the input type.
pub(super) fn accepts_null(param: &Parameter) -> bool {
    param.default.is_some() || param.input_type.is_some_and(|t| t.contains(InputType::NULL))
}

pub(super) fn must_be_listed(param: &Parameter, value: &Value) -> bool {
    param.in_list.as_deref().is_some_and(|e| Scope::parse(e, SettingMode::In) == Scope::Unsupported)
        && !(matches!(value, Value::Null) && accepts_null(param))
}

/// Can the player be asked for this argument? There is no dialog for files,
/// icons, sounds, keys, passwords (masked input), or validated colors yet.
pub(super) fn has_prompt(param: &Parameter) -> bool {
    const TYPED: [InputType; 3] = [InputType::TEXT, InputType::NUM, InputType::MESSAGE];
    param.in_list.is_some() || is_entity(param) || param.input_type.is_some_and(|t| TYPED.iter().any(|&k| t.contains(k)))
}

fn can_prompt(param: &Parameter, optional: bool) -> bool {
    has_prompt(param) || (optional && param.input_type.is_none() && param.default.is_some())
}

pub(super) fn is_pure_num(param: &Parameter) -> bool {
    param.input_type.is_some_and(|t| {
        t.contains(InputType::NUM)
            && !t.intersects(InputType::TEXT | InputType::MESSAGE | InputType::ANYTHING | InputType::COMMAND_TEXT)
    })
}

fn is_num_and_text(param: &Parameter) -> bool {
    param
        .input_type
        .is_some_and(|t| t.contains(InputType::NUM) && t.intersects(InputType::TEXT | InputType::MESSAGE))
}

fn parse_finite_num(raw: &str) -> Option<f32> {
    raw.trim().parse::<f32>().ok().filter(|n| n.is_finite())
}

fn is_entity(param: &Parameter) -> bool {
    param.input_type.is_some_and(|m| m.intersects(InputType::ATOM))
        || param
            .var_type
            .type_path
            .first()
            .is_some_and(|p| matches!(p.as_str(), "atom" | "mob" | "obj" | "area" | "turf"))
}

fn is_area_only(param: &Parameter) -> bool {
    if param.var_type.type_path.first().is_some_and(|p| p == "area") {
        return true;
    }
    param.input_type.is_some_and(|m| {
        m.contains(InputType::AREA)
            && !m.intersects(InputType::MOB | InputType::OBJ | InputType::TURF | InputType::ANYTHING)
    })
}

fn param_may_match_area(param: &Parameter) -> bool {
    let path_ok = match param.var_type.type_path.first().map(String::as_str) {
        None | Some("atom") | Some("area") | Some("datum") => true,
        _ => false,
    };
    let mask_ok = param
        .input_type
        .is_none_or(|m| m.contains(InputType::AREA) || m.contains(InputType::ANYTHING));
    path_ok && mask_ok
}

fn parameter_scope(param: &Parameter) -> Option<Scope> {
    if let Some(expr) = param.in_list.as_deref() {
        let scope = Scope::parse(expr, SettingMode::In);
        return (scope != Scope::Unsupported).then_some(scope);
    }
    if is_entity(param) {
        return Some(if is_area_only(param) {
            Scope::World
        } else {
            Scope::Nearby { distance: None, others: false, sight: true }
        });
    }
    None
}

fn world_kinds_for_param(param: &Parameter) -> &'static [Kind] {
    match param.var_type.type_path.first().map(String::as_str) {
        Some("mob") => &[Kind::Mob],
        Some("obj") => &[Kind::Obj],
        Some("area") => &[Kind::Area],
        Some("turf") => &[Kind::Turf],
        Some("atom") if param.var_type.type_path.get(1).map(String::as_str) == Some("movable") => {
            &[Kind::Mob, Kind::Obj, Kind::Movable]
        }
        _ => &[Kind::Mob, Kind::Obj, Kind::Area, Kind::Turf, Kind::Movable, Kind::Atom],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, atomic::AtomicU64, mpsc::channel};
    use std::time::Duration;

    #[test]
    fn context_menu_includes_ray_visible_atoms_in_published_view() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("menu_los.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 8
    maxy = 8
    maxz = 1
    view = 3
/turf/floor
    icon = 'floor.dmi'
/turf/wall
    icon = 'wall.dmi'
    opacity = 1
/obj/target
    icon = 'obj.dmi'
/mob
    icon = 'mob.dmi'
/world/New()
    ..()
    var/turf/w = new /turf/wall(locate(4, 3, 1))
    w.opacity = 1
    new /obj/target(locate(5, 3, 1))
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let (events, recv) = channel();
        let addr = (0..5).find_map(|_| {
            let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1))).ok().map(|_| addr)
        }).expect("loopback listener");
        let timeout = Duration::from_secs(4);
        let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        let (_ws, _) = tungstenite::client(
            format!("ws://{addr}/?key=Tester&sight=shade"), stream,
        ).unwrap();
        let crate::net::NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else { panic!("expected login") };
        let client = vm.connect(&login, out);
        let mob = vm.obj(client).unwrap().vars.get_sym(sym::MOB).unwrap().as_ref().unwrap();

        // Step 28px north (+y): ray LOS sees past wall at (4,3) to target at (5,3) via ray corner!
        vm.set_var(&Value::Ref(mob), "step_y", Value::Num(28.0)).unwrap();
        vm.send_views();
        let target = vm.obj(vm.grid.get(&(5, 3, 1)).copied().unwrap()).unwrap().contents.iter().find(|&id| {
            vm.obj(id).is_some_and(|o| o.kind == Kind::Obj)
        }).unwrap();
        let menu = Menu::new(&vm, client, mob);
        assert!(vm.view_contains(client, target), "ray-visible target should be in published view");
        assert!(menu.visible(target), "ray-visible target in published view must appear in context menu");
    }

    #[test]
    fn context_menu_localizes_dynamic_names_via_world_hook_and_verbs_via_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let i18n_dir = dir.path().join("i18n");
        std::fs::create_dir_all(&i18n_dir).unwrap();
        std::fs::write(
            i18n_dir.join("zh-Hans.json"),
            r#"{
                "names": {
                    "/obj/static_item": "静态工具箱"
                },
                "verbs": {
                    "/obj/apc/verb/pull": "拖拽终端",
                    "Examine": "检查",
                    "Pull": "拖拽"
                },
                "categories": {
                    "Object": "物体",
                    "Admin": "管理",
                    "Fun": "娱乐"
                },
                "text": {}
            }"#,
        )
        .unwrap();
        let dme = dir.path().join("ctx_i18n.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 3
    var/hook_calls = 0
    var/invoked = ""
/world/proc/dmrun_localize_display_name(atom/target, current_name, locale)
    hook_calls++
    if(locale != "zh-Hans")
        return null
    if(istype(target, /obj/apc))
        return "\improper 舰桥 APC"
    if(istype(target, /obj/unlisted))
        return "未入表动态名"
    if(istype(target, /obj/failing))
        CRASH("boom")
    if(istype(target, /obj/sleeping))
        sleep(1)
        return "too late"
    return null
/atom
    icon = 'obj.dmi'
/atom/verb/examine()
    set name = "Examine"
    set category = "Object"
    set src in view(3)
    world.invoked = "examine:[src.type]"
/obj/static_item
    name = "toolbox"
/obj/apc
    name = "area power controller"
/obj/apc/verb/pull()
    set name = "Pull"
    set category = "Admin.Fun"
    set src in view(3)
    world.invoked = "pull:apc"
/obj/unlisted
    name = "unlisted crate"
/obj/failing
    name = "broken gizmo"
/obj/sleeping
    name = "sleepy gizmo"
/world/New()
    ..()
    new /obj/static_item(locate(3, 3, 1))
    var/obj/apc/A = new /obj/apc(locate(3, 3, 1))
    A.name = "\improper Bridge APC"
    new /obj/unlisted(locate(3, 3, 1))
    var/obj/failing/F = new /obj/failing(locate(3, 3, 1))
    F.name = "Broken Renamed"
    var/obj/sleeping/S = new /obj/sleeping(locate(3, 3, 1))
    S.name = "Sleepy Renamed"
/mob/Login()
    ..()
    loc = locate(2, 3, 1)
"#,
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let catalogs = crate::i18n::load_dir(&i18n_dir);
        let mut vm = Vm::new(ctx, tree, dir.path().into(), catalogs);
        vm.boot(&[]).unwrap();

        let (tx_zh, rx_zh) = channel();
        let zh_client = vm.connect(
            &crate::net::Login {
                key: "ZhUser".into(),
                locale: "zh-Hans".into(),
                address: "127.0.0.1".into(),
                token: String::new(),
                cid: String::new(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx_zh),
        );
        let (tx_en, rx_en) = channel();
        let en_client = vm.connect(
            &crate::net::Login {
                key: "EnUser".into(),
                locale: "en".into(),
                address: "127.0.0.1".into(),
                token: String::new(),
                cid: String::new(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx_en),
        );
        vm.send_views();
        while rx_zh.try_recv().is_ok() {}
        while rx_en.try_recv().is_ok() {}

        let turf = *vm.grid.get(&(3, 3, 1)).unwrap();
        let find_obj = |vm: &Vm, path: &str| {
            vm.obj(turf)
                .unwrap()
                .contents
                .iter()
                .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == path))
                .unwrap()
        };
        let static_id = find_obj(&vm, "/obj/static_item");
        let apc_id = find_obj(&vm, "/obj/apc");
        let unlisted_id = find_obj(&vm, "/obj/unlisted");
        let failing_id = find_obj(&vm, "/obj/failing");
        let sleeping_id = find_obj(&vm, "/obj/sleeping");

        // 1. English client: zero hook calls, original names/verbs/categories.
        vm.handle_input(en_client, &json!({"t": "context_menu", "id": apc_id.0, "tile": [3, 3], "request": 1, "x": 10, "y": 20}).to_string());
        let en_menu: Json = rx_en
            .try_iter()
            .filter_map(|s| serde_json::from_str(&s).ok())
            .find(|m: &Json| m["t"] == "context_menu")
            .expect("en context_menu");
        assert_eq!(vm.obj(vm.world).unwrap().vars.get(&vm.syms, "hook_calls").and_then(Value::as_num), Some(0.0));
        let en_items = en_menu["items"].as_array().unwrap();
        let en_apc = en_items.iter().find(|it| it["id"] == apc_id.0).unwrap();
        assert_eq!(en_apc["name"], "Bridge APC");
        assert!(en_apc["verbs"].as_array().unwrap().iter().any(|v| v["proc"] == "pull" && v["name"] == "Pull" && v["cat"] == "Admin.Fun"));

        // 2. zh-Hans client: static_item skips hook (0 calls for it); dynamic APC, unlisted, failing, sleeping hit hook safely.
        vm.handle_input(zh_client, &json!({"t": "context_menu", "id": apc_id.0, "tile": [3, 3], "request": 2, "x": 10, "y": 20}).to_string());
        let zh_menu: Json = rx_zh
            .try_iter()
            .filter_map(|s| serde_json::from_str(&s).ok())
            .find(|m: &Json| m["t"] == "context_menu")
            .expect("zh context_menu");
        let zh_items = zh_menu["items"].as_array().unwrap();
        let name_of = |id: ObjId| zh_items.iter().find(|it| it["id"] == id.0).unwrap()["name"].as_str().unwrap();
        assert_eq!(name_of(static_id), "静态工具箱");
        assert_eq!(name_of(apc_id), "舰桥 APC");
        assert_eq!(name_of(unlisted_id), "未入表动态名");
        assert_eq!(name_of(failing_id), "Broken Renamed");
        assert_eq!(name_of(sleeping_id), "Sleepy Renamed");
        // Static item must not invoke the DM hook (only apc, unlisted, failing, sleeping, and the unlisted floor turf = 5).
        assert_eq!(vm.obj(vm.world).unwrap().vars.get(&vm.syms, "hook_calls").and_then(Value::as_num), Some(5.0));

        // Verbs and categories are localized while `proc` remains raw English for invocation.
        let zh_apc = zh_items.iter().find(|it| it["id"] == apc_id.0).unwrap();
        let zh_verbs = zh_apc["verbs"].as_array().unwrap();
        assert!(zh_verbs.iter().any(|v| v["proc"] == "pull" && v["name"] == "拖拽终端" && v["cat"] == "管理.娱乐"));
        assert!(zh_verbs.iter().any(|v| v["proc"] == "examine" && v["name"] == "检查" && v["cat"] == "物体"));

        // Clicking the localized verb still invokes the underlying English proc cleanly.
        vm.handle_input(
            zh_client,
            &json!({"t": "invoke_obj_verb", "id": apc_id.0, "proc": "pull", "holder": apc_id.0}).to_string(),
        );
        assert_eq!(
            vm.obj(vm.world).unwrap().vars.get(&vm.syms, "invoked").map(|v| vm.flat(v)).as_deref(),
            Some("pull:apc")
        );
    }
}
