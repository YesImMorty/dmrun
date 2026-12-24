//! Browser map popup menus. Rebuild eligibility on selection because objects,
//! sight, inventory and dynamically granted verbs can change while a menu is open.
use crate::fast::{HashMap, HashSet};
use crate::interp::{sym, Frame, Kind, RtResult, Vm};
use crate::value::{ObjId, Value};
use crate::world::view::QueryBox;
use dm::ast::{Expression, Follow, InputType, Parameter, SettingMode, Term};
use dm::objtree::NodeIndex;
use serde_json::{json, Value as Json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Scope {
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
            _ => return Self::Unsupported,
        };
        match &term.elem {
            Term::Ident(base) => match (base.as_str(), field, mode) {
                ("usr", "", SettingMode::Assign) => Self::User,
                ("usr", "" | "contents", _) => Self::Inventory,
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

    fn default_for(kind: Kind) -> Self {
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
                let published = vm.clients.get(&client);
                // DM view() includes the viewer's inventory; only map rows or
                // an explicitly displayed HUD child can supply a mouse target.
                map.atoms
                    .into_iter()
                    .filter(|id| sight.contains(id) || published.is_some_and(|c| c.view_contains(*id)))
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
                || (self.world.contains(&id) && vm.clients.get(&self.client).is_some_and(|c| c.view_contains(id)))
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
        let Some(obj) = self.vm.obj(id) else { return false };
        let ty = obj.ty;
        let path = &param.var_type.type_path;
        if !path.is_empty()
            && !self.vm.find_type(&format!("/{}", path.join("/"))).is_some_and(|p| self.vm.is_subtype(ty, p))
        {
            return false;
        }
        let mask = param.input_type;
        if mask.is_some_and(|m| {
            !m.contains(InputType::ANYTHING) && !self.vm.matches_input_type(&Value::Ref(id), m)
        }) || (mask.is_none() && path.is_empty() && param.in_list.is_none())
        {
            return false;
        }
        true
    }

    fn argument_matches(&mut self, param: &Parameter, id: ObjId) -> bool {
        if !self.argument_type_matches(param, id) {
            return false;
        }
        let scope = param
            .in_list
            .as_deref()
            .map(|e| Scope::parse(e, SettingMode::In))
            .unwrap_or(Scope::Nearby { distance: None, others: false, sight: true });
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
                let params =
                    &self.vm.active_proc(&self.vm.ty(owner).procs[name.as_str()].value[index]).parameters;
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

impl Vm {
    pub(crate) fn popup_menus_enabled(&self, client: ObjId) -> bool {
        self.obj(client).and_then(|c| c.vars.get_sym(sym::SHOW_POPUP_MENUS)).is_none_or(Value::truthy)
    }

    pub(super) fn send_context_menu(&self, client: ObjId, mob: ObjId, id: ObjId, request: &Json) {
        let mut menu = Menu::new(self, client, mob);
        let mut ids = Vec::new();
        if self.popup_menus_enabled(client) && (id.0 == 0 || menu.visible(id)) {
            if id.0 != 0 {
                ids.push(id);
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
        let mut items = Vec::new();
        for target in ids {
            let verbs: Vec<_> = menu
                .verbs(target)
                .into_iter()
                .map(|v| {
                    json!({
                        "holder":v.holder.0, "proc":v.name, "name":v.display, "cat":v.category
                    })
                })
                .collect();
            if verbs.is_empty() {
                continue;
            }
            let vars = &self.obj(target).unwrap().vars;
            let icon = vars.get_sym(sym::ICON).map(|v| self.flat(v));
            let state = vars.get_sym(sym::ICON_STATE).map(|v| self.flat(v));
            items.push(json!({"id":target.0, "name":self.view_name(target,self.catalog_for(client)),
                "icon":icon.as_deref(), "state":state.as_deref(), "verbs":verbs}));
        }
        self.send(
            client,
            json!({"t":"context_menu", "x":request["x"].as_i64(), "y":request["y"].as_i64(),
            "request": request["request"].as_u64(), "items":items}),
        );
    }

    pub(super) fn invoke_context_verb(
        &mut self,
        client: ObjId,
        mob: ObjId,
        id: ObjId,
        name: &str,
        holder: Option<u64>,
    ) {
        let mut menu = Menu::new(self, client, mob);
        if !self.popup_menus_enabled(client) || !menu.visible(id) {
            return;
        }
        let Some(v) = menu
            .verbs(id)
            .into_iter()
            .find(|v| v.name == name && holder.is_none_or(|h| h == u64::from(v.holder.0)))
        else {
            return;
        };
        let Some((owner, index)) = self.find_proc(v.owner, &v.name) else { return };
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
            let params = &vm.active_proc(&vm.ty(owner).procs[v.name.as_str()].value[index]).parameters;
            let mut args: Vec<_> = v.argument.into_iter().map(Value::Ref).collect();
            let prompted = params.len() > args.len();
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
    }

    /// The arguments for a verb whose command line left required ones out, after asking the player.
    /// None when the player backed out or no longer has the verb.
    pub(super) fn ask_command_arguments(
        &mut self,
        client: ObjId,
        mob: ObjId,
        holder: ObjId,
        owner: NodeIndex,
        name: &str,
        given: Vec<Value>,
    ) -> RtResult<Option<Vec<Value>>> {
        let params = &self.active_proc(self.ty(owner).procs[name].value.last().unwrap()).parameters;
        let title = self.verb_settings(owner, name).display.clone().unwrap_or_else(|| name.replace('_', " "));
        let mut frame = Frame::new(Value::Ref(holder), Value::Ref(mob));
        let mut args = given;
        let filled = self.ask_arguments(&mut frame, params, &mut args, client, mob, &title, false)?;
        let current = filled
            && self.client_mob(client) == Some(mob)
            && self.object_verbs(holder).iter().any(|(n, o)| n == name && *o == owner);
        Ok(current.then_some(args))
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
        let given = args.len();
        for (i, param) in params.iter().enumerate() {
            if i == args.len() {
                let value = if optional || !accepts_null(param) {
                    self.context_argument(frame, param, client, mob, title)?
                } else {
                    Value::Null
                };
                if matches!(value, Value::Null) && !accepts_null(param) {
                    return Ok(false);
                }
                self.gc_push_root(value.clone());
                args.push(value);
            }
            frame.insert_local(self.intern(&param.name), args[i].clone());
        }
        for (param, value) in params.iter().zip(&*args).skip(given) {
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
            } else if let Some(arg) = value.as_ref() {
                let mut current = Menu::new(self, client, mob);
                if !current.visible(arg) || !current.argument_matches(param, arg) {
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
    ) -> RtResult<Value> {
        let message = Value::str(&param.name);
        let title = Value::str(title);
        let source = param.in_list.as_deref().map(|e| Scope::parse(e, SettingMode::In));
        let entity = is_entity(param);
        let options: Option<Vec<Value>> =
            if let Some(expr) = param.in_list.as_deref().filter(|_| source == Some(Scope::Unsupported)) {
                let Value::List(list) = self.eval(frame, expr)? else { return Ok(Value::Null) };
                let menu = Menu::new(self, client, mob);
                Some(
                    self.list_items_vec(&list)
                        .into_iter()
                        .filter(|value| value.as_ref().is_none_or(|id| menu.argument_type_matches(param, id)))
                        .collect(),
                )
            } else if entity || source.is_some() {
                let mut menu = Menu::new(self, client, mob);
                let mut ids: Vec<_> = menu.world.union(&menu.screen).copied().collect();
                ids.sort_by_key(|id| id.0);
                Some(
                    ids.into_iter()
                        .filter(|&id| menu.visible(id) && menu.argument_matches(param, id))
                        .map(Value::Ref)
                        .collect(),
                )
            } else {
                None
            };
        let default = param
            .default
            .as_ref()
            .map(|e| self.eval(frame, e))
            .transpose()?
            .map(|v| self.flat(&v).to_string());
        // Backing out of a required argument drops the verb.
        let cancelable = true;
        let Some(options) = options else {
            let kind = match param.input_type {
                Some(t) if t.contains(InputType::NUM) => "num",
                Some(t) if t.contains(InputType::MESSAGE) => "message",
                _ => "text",
            };
            return self.prompt(&Value::Ref(client), kind, &message, &title, &[], default, cancelable);
        };
        if options.is_empty() {
            return Ok(Value::Null);
        }
        for value in &options {
            self.gc_push_root(value.clone());
        }
        let labels: Vec<_> = options.iter().map(|v| self.flat(v).to_string()).collect();
        let picked = self.prompt(&Value::Ref(client), "list", &message, &title, &labels, default, cancelable)?;
        if matches!(picked, Value::Null) {
            return Ok(Value::Null);
        }
        let label = self.flat(&picked);
        Ok(options.into_iter().zip(labels).find(|(_, s)| s == label.as_ref()).map_or(Value::Null, |(v, _)| v))
    }
}

/// May this argument be left out? A default value counts as `null` in the input type.
pub(super) fn accepts_null(param: &Parameter) -> bool {
    param.default.is_some() || param.input_type.is_some_and(|t| t.contains(InputType::NULL))
}

/// Can the player be asked for this argument? There is no dialog for files.
pub(super) fn has_prompt(param: &Parameter) -> bool {
    const TYPED: [InputType; 5] = [InputType::TEXT, InputType::NUM, InputType::MESSAGE, InputType::PASSWORD, InputType::COLOR];
    param.in_list.is_some() || is_entity(param) || param.input_type.is_some_and(|t| TYPED.iter().any(|&k| t.contains(k)))
}

fn is_entity(param: &Parameter) -> bool {
    param.input_type.is_some_and(|m| m.intersects(InputType::ATOM))
        || param
            .var_type
            .type_path
            .first()
            .is_some_and(|p| matches!(p.as_str(), "atom" | "mob" | "obj" | "area" | "turf"))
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
        assert!(vm.clients[&client].view_contains(target), "ray-visible target should be in published view");
        assert!(menu.visible(target), "ray-visible target in published view must appear in context menu");
    }
}
