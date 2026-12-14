//! A dedicated, single-session child. The only parsed source is the literal
//! below. The wire schema has no file, path, expression, proc or type fields.
use crate::{
    interp::Vm,
    value::{ObjId, Value},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::io::{self, BufRead, Read, Write};

const SOURCE: &str = r#"
/world
    name = "Atelier"
    maxx = 1
    maxy = 1
    maxz = 1
/turf
    var/material = 0
/obj/fixture
    var/enabled = 0
    proc/toggle()
        enabled = !enabled
        return enabled
/obj/fixture/door
    density = 1
    opacity = 1
    toggle()
        density = !density
        opacity = density
        return !density
/obj/fixture/lamp
    enabled = 1
/obj/fixture/console
    density = 1
    toggle()
        var/powered = ..()
        for(var/obj/fixture/lamp/light in range(3, src))
            light.enabled = powered
        return powered
/obj/fixture/crate
    density = 1
/obj/fixture/table
    density = 1
/obj/fixture/chair
/obj/fixture/plant
/obj/fixture/spawn_point
/obj/fixture/marker
/mob/builder
    density = 1
    proc/advance(heading)
        dir = heading
        return step(src, heading)
    proc/operate(obj/fixture/item)
        if(get_dist(src, item) > 1)
            return -1
        if(istype(item, /obj/fixture/door) && item.loc == loc)
            return -2
        return item.toggle()
"#;

const LIMIT: usize = 8 * 1024 * 1024;
const MAX_PROPS: usize = 65_536;
type Result<T> = std::result::Result<T, &'static str>;
const FAULT: &str = "runtime_error";

#[derive(Deserialize, Serialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Ground {
    Space,
    Floor,
    Grate,
    Plate,
    Wall,
    Window,
    Water,
}

#[derive(Deserialize, Serialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Door,
    Lamp,
    Crate,
    Console,
    Plant,
    Chair,
    Table,
    Spawn,
    Unknown,
}

impl Kind {
    fn path(self) -> &'static str {
        match self {
            Self::Door => "/obj/fixture/door",
            Self::Lamp => "/obj/fixture/lamp",
            Self::Crate => "/obj/fixture/crate",
            Self::Console => "/obj/fixture/console",
            Self::Plant => "/obj/fixture/plant",
            Self::Chair => "/obj/fixture/chair",
            Self::Table => "/obj/fixture/table",
            Self::Spawn => "/obj/fixture/spawn_point",
            Self::Unknown => "/obj/fixture/marker",
        }
    }
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
struct Prop {
    kind: Kind,
    dir: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    open: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lit: Option<bool>,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
struct Cell {
    ground: Ground,
    props: Vec<Prop>,
}

impl Cell {
    fn blocked(&self) -> bool {
        matches!(self.ground, Ground::Wall | Ground::Window | Ground::Space)
    }
    fn walkable(&self) -> bool {
        !self.blocked()
            && !self.props.iter().any(|p| match p.kind {
                Kind::Door => !p.open.unwrap_or(false),
                Kind::Crate | Kind::Console | Kind::Table => true,
                _ => false,
            })
    }
}

#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
struct Actor {
    x: usize,
    y: usize,
    dir: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    x: usize,
    y: usize,
    cell: Cell,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Load {
        width: usize,
        height: usize,
        cells: Vec<Cell>,
        player: Option<Actor>,
    },
    Patch {
        edits: Vec<Edit>,
    },
    Place {
        x: usize,
        y: usize,
    },
    Move {
        dir: u8,
    },
    Use {
        x: usize,
        y: usize,
    },
    Look {},
}

fn facing(dir: u8) -> bool {
    matches!(dir, 1 | 2 | 4 | 8)
}

struct Plan {
    width: usize,
    height: usize,
    cells: Vec<Cell>,
}

impl Plan {
    fn index(&self, x: usize, y: usize) -> Result<usize> {
        if !(1..=self.width).contains(&x) || !(1..=self.height).contains(&y) {
            return Err("out_of_bounds");
        }
        Ok((y - 1) * self.width + x - 1)
    }

    fn spawn(&self, requested: Option<Actor>) -> Result<Actor> {
        let mut total = 0;
        let mut first = None;
        let mut spawn = None;
        for (i, cell) in self.cells.iter().enumerate() {
            total += cell.props.len();
            if cell.props.len() > 16 || total > MAX_PROPS {
                return Err("too_many_props");
            }
            if cell.props.iter().any(|p| !facing(p.dir)) {
                return Err("invalid_direction");
            }
            if cell.walkable() {
                let make = |dir| Actor {
                    x: i % self.width + 1,
                    y: i / self.width + 1,
                    dir,
                };
                first.get_or_insert_with(|| make(2));
                if let Some(p) = cell.props.iter().find(|p| p.kind == Kind::Spawn) {
                    spawn.get_or_insert_with(|| make(p.dir));
                }
            }
        }
        if let Some(actor) = requested {
            if !facing(actor.dir) {
                return Err("invalid_direction");
            }
            if self.cells[self.index(actor.x, actor.y)?].walkable() {
                return Ok(actor);
            }
        }
        spawn.or(first).ok_or("no_walkable_cell")
    }
}

struct Program {
    ctx: &'static dm::Context,
    tree: &'static dm::objtree::ObjectTree,
    tmp: tempfile::TempDir,
}

impl Program {
    fn compile() -> anyhow::Result<Self> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("preview.dme");
        std::fs::write(&path, SOURCE)?;
        // No project discovery, config loading, shell arguments or user predefines.
        let (ctx, tree, _) = crate::load_with_history(&path, &[], false, false, None, None)?;
        Ok(Self { ctx, tree, tmp })
    }

    fn boot(&self, plan: Plan, actor: Actor) -> Result<World> {
        let mut vm = Vm::new(
            self.ctx,
            self.tree,
            self.tmp.path().into(),
            Default::default(),
        );
        vm.headless = true;
        vm.boot(&[]).map_err(|_| FAULT)?;
        vm.resize_world("maxx", plan.width as i32)
            .map_err(|_| FAULT)?;
        vm.resize_world("maxy", plan.height as i32)
            .map_err(|_| FAULT)?;
        let mob = vm
            .instantiate(vm.find_type("/mob/builder").ok_or(FAULT)?)
            .map_err(|_| FAULT)?;
        let mut world = World {
            vm,
            mob,
            props: vec![Vec::new(); plan.cells.len()],
            plan,
        };
        for i in 0..world.props.len() {
            world.install(i)?;
        }
        world.place(actor)?;
        Ok(world)
    }
}

struct World {
    vm: Vm,
    mob: ObjId,
    plan: Plan,
    props: Vec<Vec<ObjId>>,
}

fn set(vm: &mut Vm, id: ObjId, field: &str, value: impl Into<f32>) -> Result<()> {
    vm.set_var(&Value::Ref(id), field, Value::Num(value.into()))
        .map_err(|_| FAULT)
}

impl World {
    fn turf(&self, x: usize, y: usize) -> Result<ObjId> {
        self.vm
            .grid
            .get(&(x as i32, y as i32, 1))
            .copied()
            .ok_or(FAULT)
    }

    fn install(&mut self, i: usize) -> Result<()> {
        let cell = &self.plan.cells[i];
        let turf = self.turf(i % self.plan.width + 1, i / self.plan.width + 1)?;
        for id in self.props[i].drain(..) {
            self.vm.delete(id).map_err(|_| FAULT)?;
        }
        set(&mut self.vm, turf, "material", cell.ground as u8)?;
        set(&mut self.vm, turf, "density", u8::from(cell.blocked()))?;
        set(
            &mut self.vm,
            turf,
            "opacity",
            u8::from(cell.ground == Ground::Wall),
        )?;
        for prop in &cell.props {
            let ty = self.vm.find_type(prop.kind.path()).ok_or(FAULT)?;
            let id = self.vm.instantiate(ty).map_err(|_| FAULT)?;
            set(&mut self.vm, id, "dir", prop.dir)?;
            match prop.kind {
                Kind::Door if prop.open.unwrap_or(false) => {
                    set(&mut self.vm, id, "density", 0u8)?;
                    set(&mut self.vm, id, "opacity", 0u8)?;
                }
                Kind::Lamp | Kind::Console => {
                    let lit = prop.lit.unwrap_or(prop.kind == Kind::Lamp);
                    set(&mut self.vm, id, "enabled", u8::from(lit))?;
                }
                _ => {}
            }
            self.vm.relocate(id, Some(turf));
            self.props[i].push(id);
        }
        Ok(())
    }

    fn actor(&mut self) -> Result<Actor> {
        let (x, y, _) = self.vm.coords(self.mob).ok_or(FAULT)?;
        let dir = self
            .vm
            .get_var(&Value::Ref(self.mob), "dir")
            .map_err(|_| FAULT)?
            .as_num()
            .ok_or(FAULT)? as u8;
        Ok(Actor {
            x: x as usize,
            y: y as usize,
            dir,
        })
    }

    fn place(&mut self, actor: Actor) -> Result<()> {
        let turf = self.turf(actor.x, actor.y)?;
        if self.vm.blocker(turf, self.mob).is_some() {
            return Err(FAULT);
        }
        self.vm.relocate(self.mob, Some(turf));
        set(&mut self.vm, self.mob, "dir", actor.dir)
    }

    fn invoke(&mut self, action: &'static str, value: Value) -> Result<f32> {
        let mob = Value::Ref(self.mob);
        self.vm.budget = 0;
        self.vm
            .run_task(move |vm| vm.call_proc(mob.clone(), action, vec![(None, value)], mob))
            .ok_or(FAULT)?
            .map_err(|_| FAULT)?
            .as_num()
            .ok_or(FAULT)
    }

    fn operate(&mut self, x: usize, y: usize, changes: &mut Vec<Json>) -> Result<&'static str> {
        let i = self.plan.index(x, y)?;
        let Some(j) = self.plan.cells[i]
            .props
            .iter()
            .rposition(|p| matches!(p.kind, Kind::Door | Kind::Lamp | Kind::Console))
        else {
            return Ok("nothing");
        };
        let action = self.invoke("operate", Value::Ref(self.props[i][j]))?;
        if action == -1.0 {
            return Ok("out_of_reach");
        }
        if action == -2.0 {
            return Ok("occupied");
        }
        let on = action != 0.0;
        let prop = &mut self.plan.cells[i].props[j];
        let event = match prop.kind {
            Kind::Door => {
                prop.open = Some(on);
                if on {
                    "door_opened"
                } else {
                    "door_closed"
                }
            }
            Kind::Lamp => {
                prop.lit = Some(on);
                if on {
                    "lamp_on"
                } else {
                    "lamp_off"
                }
            }
            Kind::Console => {
                prop.lit = Some(on);
                if on {
                    "console_on"
                } else {
                    "console_off"
                }
            }
            _ => return Err(FAULT),
        };
        if prop.kind == Kind::Console {
            // Read back only the affected square, including stacked lamps.
            // The DM procedure decides which fixtures actually changed.
            for row in y.saturating_sub(3).max(1)..=(y + 3).min(self.plan.height) {
                for col in x.saturating_sub(3).max(1)..=(x + 3).min(self.plan.width) {
                    let index = self.plan.index(col, row)?;
                    let cell = &mut self.plan.cells[index];
                    let mut changed = false;
                    for (p, id) in cell.props.iter_mut().zip(&self.props[index]) {
                        if p.kind != Kind::Lamp {
                            continue;
                        }
                        let lit = self
                            .vm
                            .get_var(&Value::Ref(*id), "enabled")
                            .map_err(|_| FAULT)?
                            .truthy();
                        if p.lit.unwrap_or(true) != lit {
                            p.lit = Some(lit);
                            changed = true;
                        }
                    }
                    if changed && i != index {
                        changes.push(json!({"x":col,"y":row,"cell":cell}));
                    }
                }
            }
        }
        changes.insert(0, json!({"x":x,"y":y,"cell":self.plan.cells[i]}));
        Ok(event)
    }

    fn patch(&mut self, program: &Program, edits: Vec<Edit>) -> Result<&'static str> {
        if edits.len() > self.plan.cells.len() {
            return Err("too_many_edits");
        }
        let mut plan = Plan {
            width: self.plan.width,
            height: self.plan.height,
            cells: self.plan.cells.clone(),
        };
        let mut changed = Vec::new();
        let mut seen = vec![false; plan.cells.len()];
        for edit in edits {
            let index = plan.index(edit.x, edit.y)?;
            if std::mem::replace(&mut seen[index], true) {
                return Err("duplicate_cell");
            }
            plan.cells[index] = edit.cell;
            changed.push(index);
        }
        let current = self.actor()?;
        let actor = plan.spawn(Some(current))?;
        // DM object IDs are monotonic. Bound tombstones across a long edit session.
        if self.vm.objs.len() > MAX_PROPS * 2 {
            *self = program.boot(plan, actor)?;
        } else {
            self.plan = plan;
            for i in changed {
                self.install(i)?;
            }
            self.place(actor)?;
        }
        Ok(if (actor.x, actor.y) == (current.x, current.y) {
            "patched"
        } else {
            "relocated"
        })
    }
}

fn dispatch(program: &Program, state: &mut Option<World>, request: Request) -> Result<Json> {
    let mut changes = Vec::new();
    let event = if let Request::Load {
        width,
        height,
        cells,
        player,
    } = request
    {
        if !(1..=128).contains(&width)
            || !(1..=128).contains(&height)
            || cells.len() != width * height
        {
            return Err("invalid_size");
        }
        let plan = Plan {
            width,
            height,
            cells,
        };
        let actor = plan.spawn(player)?;
        *state = Some(program.boot(plan, actor)?);
        "loaded"
    } else {
        let w = state.as_mut().ok_or("not_loaded")?;
        match request {
            Request::Patch { edits } => w.patch(program, edits)?,
            Request::Place { x, y } => {
                let i = w.plan.index(x, y)?;
                if w.plan.cells[i].walkable() {
                    let dir = w.actor()?.dir;
                    w.place(Actor { x, y, dir })?;
                    "placed"
                } else {
                    "blocked"
                }
            }
            Request::Move { dir } => {
                if !facing(dir) {
                    return Err("invalid_direction");
                }
                if w.invoke("advance", Value::Num(dir.into()))? != 0.0 {
                    "moved"
                } else {
                    "blocked"
                }
            }
            Request::Use { x, y } => w.operate(x, y, &mut changes)?,
            Request::Look {} => "look",
            Request::Load { .. } => unreachable!(),
        }
    };
    let player = state.as_mut().ok_or(FAULT)?.actor()?;
    Ok(json!({"ok":true,"player":player,"changes":changes,"event":event}))
}

fn reply(out: &mut impl Write, json: Json) -> anyhow::Result<()> {
    serde_json::to_writer(&mut *out, &json)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

pub(super) fn run() -> anyhow::Result<()> {
    // Dedicated child entry point, before any worker threads or project setup.
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("DMRUN_") {
            std::env::remove_var(key);
        }
    }
    std::env::set_var("DMRUN_CACHE", "0");
    let program = Program::compile()?;
    let mut state = None;
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    reply(&mut out, json!({"ok":true,"ready":true,"protocol":1}))?;
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut input)
            .take((LIMIT + 1) as u64)
            .read_until(b'\n', &mut line)?
            == 0
        {
            break;
        }
        let result = if line.len() > LIMIT {
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            Err("line_too_long")
        } else {
            serde_json::from_slice(&line)
                .map_err(|_| "invalid_request")
                .and_then(|req| dispatch(&program, &mut state, req))
        };
        if matches!(result, Err(FAULT)) {
            state = None;
        }
        reply(
            &mut out,
            result.unwrap_or_else(|error| json!({"ok":false,"error":error})),
        )?;
    }
    Ok(())
}
