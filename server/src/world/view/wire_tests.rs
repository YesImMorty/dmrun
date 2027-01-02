//! An independent wire oracle. Scan the map without pass caches and serialize
//! each appearance from the live VM, even for a completely unchanged frame.
use super::*;
use std::sync::mpsc::{channel, Receiver};

type WireRows = Vec<(ObjId, String)>;

// Session threads complete WebSocket handshakes concurrently. Allocate clients
// in accept order so each fixture controls the intended viewer and wire IDs.
fn connect_in_order<const N: usize>(
    vm: &mut Vm,
    recv: &Receiver<crate::net::NetEvent>,
    timeout: std::time::Duration,
    keys: [&str; N],
) -> [ObjId; N] {
    let mut sessions = std::array::from_fn::<_, N, _>(|_| {
        let crate::net::NetEvent::Connect { conn, login, out } = recv.recv_timeout(timeout).unwrap() else {
            panic!("expected connect");
        };
        (conn, login, out)
    });
    sessions.sort_by_key(|(conn, _, _)| *conn);
    for ((_, login, _), key) in sessions.iter().zip(keys) {
        assert_eq!(login.key, key);
    }
    sessions.map(|(_, login, out)| vm.connect(&login, out))
}

#[derive(PartialEq)]
struct Frame {
    header: String,
    eye: u32,
    mob: u32,
    z: i32,
    eye_step: [i32; 2],
    pipeline: bool,
    atoms: WireRows,
    screen: WireRows,
}

fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}
fn num(v: f32) -> String {
    serde_json::to_string(&v).unwrap()
}

fn frame(vm: &mut Vm, client: ObjId) -> Frame {
    let mut candidates = Vec::new();
    let (mob, (cx, cy, z), (rx, ry)) = vm.client_map_positioned(client, &mut candidates).unwrap();
    let pipeline = crate::appearance::render_pipeline();
    let see = vm.obj(mob).unwrap().vars.get_sym(sym::SEE_INVISIBLE).and_then(Value::as_num).unwrap_or(0.0);
    let mut atoms = Vec::new();
    let mut placements = HashMap::default();
    for (id, x, y, rank) in candidates {
        let vars = &vm.obj(id).unwrap().vars;
        let glide = if matches!(vars.get_sym(sym::ANIMATE_MOVEMENT), Some(Value::Num(0.0))) {
            -1.0
        } else { vars.get_sym(sym::GLIDE_SIZE).and_then(Value::as_num).unwrap_or(0.0) };
        placements.insert(id, (x, y, rank, glide));
        if !vm.visible_to(mob, id) {
            continue;
        }
        let Some(app) = vm.serialize_appearance(&Value::Ref(id), None, 0, false, see) else { continue };
        let name = quoted(&vm.view_name(id, vm.catalog_for(client)));
        let g = if rank > 0 && glide != 0.0 { format!(",{}", num(glide)) } else { String::new() };
        atoms.push((id, format!("[{},{x},{y},{rank},{name},{app}{g}]", id.0)));
    }
    let mut hidden = crate::fast::HashSet::default();
    let mut images = Vec::new();
    if let Some(Value::List(list)) = vm.obj(client).unwrap().vars.get_sym(sym::IMAGES).cloned() {
        for img in list.borrow().items.iter().filter_map(Value::as_ref) {
            if !vm.visible_to(mob, img) {
                continue;
            }
            let Some(loc) = vm.obj(img).unwrap().vars.get_sym(sym::LOC).and_then(Value::as_ref) else { continue };
            let Some((x, y, rank, glide)) = placements.get(&loc) else { continue };
            let loc_layer = vm.effective_image_loc_layer(loc, None);
            let mut app = String::new();
            let mut vis = crate::appearance::TurfVisibility::new(see);
            if !vm.write_view_appearance_image(
                &mut app,
                img,
                crate::appearance::ImageAppearanceOverrides {
                    resolved_plane: None,
                    resolved_layer: Some(loc_layer),
                    force_mouse_opacity: None,
                    inherited_alpha: None,
                    force_reset_alpha: false,
                },
                &mut vis,
            ) {
                continue;
            }
            if vm.obj(img).unwrap().vars.get_sym(sym::OVERRIDE).is_some_and(Value::truthy) {
                hidden.insert(loc);
            }
            let vars = &vm.obj(loc).unwrap().vars;
            let offset = |keys: &[Sym]| num(keys.iter().filter_map(|&k| vars.get_sym(k).and_then(Value::as_num)).sum());
            let ax = offset(&[sym::PIXEL_X, sym::PIXEL_W, sym::STEP_X]);
            let ay = offset(&[sym::PIXEL_Y, sym::PIXEL_Z, sym::STEP_Y]);
            let mouse = vars.get_sym(sym::MOUSE_OPACITY).and_then(Value::as_num).unwrap_or(1.0) as u8;
            let loc_plane = vm.effective_image_loc_plane(loc, None);
            let plane = if loc_plane != 0.0 { format!(",{}", num(loc_plane)) } else { String::new() };
            images.push((img, format!("[{},{x},{y},{rank},\"\",{app},{},{},{ax},{ay},{mouse}{plane}]", img.0, num(*glide), loc.0)));
        }
    }
    atoms.retain(|(id, _)| !hidden.contains(id));
    atoms.extend(images);
    let mut screen = Vec::new();
    for id in vm.client_screen(client) {
        let o = vm.obj(id).unwrap();
        let names = |key| o.vars.get_sym(key).map_or(String::new(), |v| vm.flat(v).to_string());
        let sl = names(sym::SCREEN_LOC);
        let name = names(sym::NAME);
        let flags = o.vars.get_sym(sym::APPEARANCE_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as i32;
        if sl.is_empty() && flags & 128 == 0 || !pipeline && !names(sym::RENDER_TARGET).is_empty() {
            continue;
        }
        if let Some(app) = vm.serialize_appearance(&Value::Ref(id), None, 0, false, see) {
            screen.push((id, format!("[{},{},{},{app}]", id.0, quoted(&sl), quoted(&name))));
        }
    }
    let eye = vm.obj(client).unwrap().vars.get_sym(sym::EYE).and_then(Value::as_ref).unwrap_or(mob);
    let mut eye_step = [0, 0];
    if let Some(o) = vm.eye_turf_carrier(eye) {
        for (step, key) in eye_step.iter_mut().zip([sym::STEP_X, sym::STEP_Y]) {
            *step = o.vars.get_sym(key).and_then(Value::as_num).unwrap_or(0.0) as i32;
        }
    }
    Frame {
        eye: eye.0,
        mob: mob.0,
        z,
        eye_step,
        header: format!("\"cx\":{cx},\"cy\":{cy},\"rx\":{rx},\"ry\":{ry},\"tl\":{}", num(vm.tick_lag())),
        pipeline,
        atoms,
        screen,
    }
}

fn packet(old: Option<&Frame>, f: &Frame, time: Option<f32>) -> String {
    let joined = |rows: &WireRows| rows.iter().map(|(_, r)| r.as_str()).collect::<Vec<_>>().join(",");
    let atoms = joined(&f.atoms);
    let screen = joined(&f.screen);
    let h = &f.header;
    let p = f.pipeline;
    let mut suffix = time.map(|t| format!(",\"wt\":{t}")).unwrap_or_default();
    let [sx, sy] = f.eye_step;
    if sx != 0 || sy != 0 {
        write!(suffix, ",\"eyeStep\":[{sx},{sy}]").unwrap();
    }
    write!(suffix, ",\"eyeId\":{},\"mobId\":{},\"cz\":{}", f.eye, f.mob, f.z).unwrap();
    let full = format!("{{\"t\":\"view\",{h},\"atoms\":[{atoms}],\"screen\":[{screen}],\"pipeline\":{p}{suffix}}}");
    if let Some(old) = old {
        let diff = |key, order_key, old: &WireRows, new: &WireRows| {
            let previous: HashMap<_, _> = old.iter().map(|(id, r)| (*id, r)).collect();
            let changed = new
                .iter()
                .filter(|(id, r)| previous.get(id) != Some(&r))
                .map(|(_, r)| r.as_str())
                .collect::<Vec<_>>()
                .join(",");
            let order = new.iter().map(|(id, _)| id.0.to_string()).collect::<Vec<_>>().join(",");
            format!("\"{key}\":[{changed}],\"{order_key}\":[{order}]")
        };
        let a = diff("atoms", "atom_order", &old.atoms, &f.atoms);
        let s = diff("screen", "screen_order", &old.screen, &f.screen);
        let delta = format!("{{\"t\":\"view_delta\",{h},\"pipeline\":{p},{a},{s}{suffix}}}");
        if delta.len() - suffix.len() < 96 + atoms.len() + screen.len() {
            return delta;
        }
    }
    full
}

struct Peer {
    id: ObjId,
    rx: Receiver<String>,
    previous: Option<Frame>,
    delta: bool,
}

fn join(vm: &mut Vm, name: &str, delta: bool) -> Peer {
    let (tx, rx) = channel();
    let login = crate::net::Login {
        key: name.into(),
        locale: "en".into(),
        address: "127.0.0.1".into(),
        token: String::new(),
        cid: String::new(),
        view_delta: delta,
    };
    Peer { id: vm.connect(&login, crate::net::WsOut::from_channel(tx)), rx, previous: None, delta }
}

#[test]
fn pixel_eye_edge_only_publishes_visible_terrain_for_rendering() {
    use crate::net::{self, NetEvent};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, atomic::AtomicU64};
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("edge.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 8
    maxy = 8
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
    var/atom/movable/lighting_object/lighting_object
/atom/movable/lighting_object
    icon = 'turf-light.dmi'
    invisibility = 60
    var/turf/affected_turf
/obj/secret
    icon = 'secret.dmi'
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let wall = *vm.grid.get(&(5, 3, 1)).unwrap();
    vm.set_var(&Value::Ref(wall), "opacity", Value::Num(1.0)).unwrap();
    let hidden = *vm.grid.get(&(6, 3, 1)).unwrap();
    let visible = *vm.grid.get(&(6, 5, 1)).unwrap();
    let secret = vm.instantiate(vm.find_type("/obj/secret").unwrap()).unwrap();
    vm.relocate(secret, Some(visible));

    let attach = |vm: &mut Vm, parent, child| {
        let list = vm.get_var(&Value::Ref(parent), "vis_contents").unwrap();
        vm.call_value_method(list, "Add", vec![Value::Ref(child)]).unwrap();
    };
    let own_light = |vm: &mut Vm, turf, owner| {
        let id = vm.instantiate(vm.find_type("/atom/movable/lighting_object").unwrap()).unwrap();
        vm.set_var(&Value::Ref(turf), "lighting_object", Value::Ref(id)).unwrap();
        vm.set_var(&Value::Ref(id), "affected_turf", Value::Ref(owner)).unwrap();
        attach(vm, turf, id);
        id
    };
    let light = own_light(&mut vm, visible, visible);
    let hidden_light = own_light(&mut vm, hidden, hidden);
    let foreign = *vm.grid.get(&(6, 1, 1)).unwrap();
    let foreign_light = own_light(&mut vm, foreign, visible);

    let (events, recv) = channel();
    let addr = (0..5).find_map(|_| {
        let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1))).ok().map(|_| addr)
    }).expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    let (mut ws, _) = tungstenite::client(
        format!("ws://{addr}/?key=Edge&view=delta&edge=guard&appearances=cache&order=runs"), stream,
    ).unwrap();
    let NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else { panic!("expected login") };
    let client = vm.connect(&login, out);
    let mob = vm.client_mob(client).unwrap();
    assert!(vm.set_player_step(mob, 8.0, 0.0));
    vm.send_views();
    let mut read_view = || loop {
        let line = ws.read().unwrap().into_text().unwrap();
        let msg: serde_json::Value = serde_json::from_str(&line).unwrap();
        if msg["t"] == "view" || msg["t"] == "view_delta" { break msg; }
    };
    let full = read_view();
    let guard = full["edgeGuard"].as_array().unwrap();
    assert!(guard.iter().any(|id| *id == visible.0));
    assert!(!guard.iter().any(|id| *id == hidden.0));
    let rows = full["atoms"].as_array().unwrap();
    let published = rows.iter().find(|row| row[0] == visible.0).unwrap().to_string();
    assert!(published.contains("turf-light.dmi"));
    assert!(!published.contains("secret.dmi"));
    for id in [hidden, hidden_light, light, foreign, foreign_light, secret] {
        assert!(!guard.iter().any(|i| *i == id.0));
        assert!(!rows.iter().any(|row| row[0] == id.0));
        assert!(!vm.view_contains(client, id));
    }
    let private_image = vm.instantiate(vm.find_type("/image").unwrap()).unwrap();
    vm.set_var(&Value::Ref(private_image), "icon", Value::cached_resource("private.dmi")).unwrap();
    vm.set_var(&Value::Ref(private_image), "loc", Value::Ref(visible)).unwrap();
    vm.set_var(&Value::Ref(client), "images", Value::list(vec![Value::Ref(private_image)])).unwrap();
    assert!(!full.to_string().contains("private.dmi"));
    vm.relocate(secret, Some(hidden));
    let guarded_ids = |packet: &serde_json::Value, id: ObjId| {
        packet["edgeGuard"].as_array().into_iter().flatten().any(|row| *row == id.0)
    };
    for see_terrain in [SEE_TURFS, SEE_THRU] {
        vm.set_var(&Value::Ref(mob), "sight", Value::Num(see_terrain as f32)).unwrap();
        vm.send_views();
        let through = read_view();
        assert!(guarded_ids(&through, hidden));
        assert!(!guarded_ids(&through, hidden_light));
        assert!(!guarded_ids(&through, secret));
        assert!(!through.to_string().contains("secret.dmi"));
        assert!(!through.to_string().contains("private.dmi"));
        assert!(!vm.view_contains(client, hidden));
        assert!(!vm.view_contains(client, secret));

        vm.set_var(&Value::Ref(hidden), "invisibility", Value::Num(99.0)).unwrap();
        vm.send_views();
        let invisible = read_view();
        assert!(!guarded_ids(&invisible, hidden));
        vm.set_var(&Value::Ref(hidden), "invisibility", Value::Num(0.0)).unwrap();
    }
    let remote_eye = vm.instantiate(vm.find_type("/obj/secret").unwrap()).unwrap();
    let origin = *vm.grid.get(&(3, 3, 1)).unwrap();
    vm.relocate(remote_eye, Some(origin));
    assert!(vm.set_cell_step(remote_eye, 8.0, 0.0));
    vm.set_var(&Value::Ref(client), "eye", Value::Ref(remote_eye)).unwrap();
    vm.set_var(&Value::Ref(client), "perspective", Value::Num(1.0)).unwrap();
    vm.send_views();
    let remote = read_view();
    assert!(guarded_ids(&remote, visible));
    assert!(!guarded_ids(&remote, hidden));
    vm.set_var(&Value::Ref(client), "eye", Value::Ref(mob)).unwrap();
    vm.set_var(&Value::Ref(mob), "sight", Value::Num(0.0)).unwrap();
    attach(&mut vm, light, secret);
    vm.send_views();
    let rejected = read_view();
    assert!(!rejected["edgeGuard"].as_array().into_iter().flatten().any(|id| *id == visible.0));
    assert!(!rejected.to_string().contains("private.dmi"));
    assert!(!vm.view_contains(client, private_image));
    assert!(!rows.iter().any(|row| row[0] == hidden.0 || row[0] == secret.0));
    assert!(!vm.view_contains(client, visible));
    assert!(vm.view_contains(client, wall));

    assert!(vm.set_player_step(mob, 0.0, 0.0));
    vm.send_views();
    let delta = read_view();
    assert_eq!(delta["t"], "view_delta");
    assert!(delta.get("edgeGuard").is_none());
    assert!(!vm.clients[&client].last_snapshot.as_ref().unwrap().atoms.index.contains_key(&visible));

    let next = *vm.grid.get(&(4, 3, 1)).unwrap();
    vm.relocate(mob, Some(next));
    vm.send_views();
    let settled = read_view();
    assert_eq!(settled["cx"], 4);
    assert!(vm.view_contains(client, visible));
    assert!(vm.view_contains(client, private_image));
    assert!(!vm.view_contains(client, secret));

    vm.set_var(&Value::Ref(wall), "opacity", Value::Num(0.0)).unwrap();
    vm.send_views();
    read_view();
    assert!(vm.view_contains(client, secret));

    vm.set_var(&Value::Ref(wall), "opacity", Value::Num(1.0)).unwrap();
    vm.send_views();
    read_view();
    assert!(!vm.view_contains(client, secret));

    vm.set_var(&Value::Ref(wall), "opacity", Value::Num(0.0)).unwrap();
    vm.send_views();
    read_view();
    assert!(vm.view_contains(client, secret));
    vm.set_var(&Value::Ref(wall), "opacity", Value::Num(1.0)).unwrap();
    vm.relocate(mob, vm.grid.get(&(3, 3, 1)).copied());
    assert!(vm.set_player_step(mob, 8.0, 0.0));
    vm.send_views();
    let moving = read_view();
    let revoked = moving["edgeForget"].as_array().unwrap();
    assert!(revoked.contains(&serde_json::json!([6, 3])));
    assert!(!revoked.contains(&serde_json::json!([6, 5])));
    assert!(!vm.view_contains(client, secret));

    vm.set_var(&Value::Ref(wall), "opacity", Value::Num(0.0)).unwrap();
    vm.relocate(mob, vm.grid.get(&(4, 4, 1)).copied());
    for sx in [-1, 0, 1] {
        for sy in [-1, 0, 1] {
            if sx == 0 && sy == 0 { continue; }
            assert!(vm.set_player_step(mob, (8 * sx) as f32, (8 * sy) as f32));
            vm.send_views();
            let message = read_view();
            let ids = message["edgeGuard"].as_array().unwrap();
            let expected: crate::fast::HashSet<_> = (-3..=3).flat_map(|dx| {
                (-3..=3).filter_map(move |dy| {
                    let side = sx != 0 && dx == sx * 3 && (-2..=2).contains(&dy);
                    let cap = sy != 0 && dy == sy * 3 && (-(2 - sx.min(0))..=2 + sx.max(0)).contains(&dx);
                    (side || cap).then_some((4 + dx, 4 + dy, 1))
                })
            }).filter(|position| *position != (6, 1, 1)) // The foreign light is excluded by ownership.
              .filter_map(|position| vm.grid.get(&position).map(|id| u64::from(id.0)))
              .collect();
            let live: crate::fast::HashSet<_> = ids.iter().map(|id| id.as_u64().unwrap()).collect();
            assert_eq!(live, expected);
        }
    }
}

#[test]
fn edge_guard_allows_nullspace_turf_visual_overlays_without_leaking_nonlocal_children() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("edge_gas.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 9
    maxy = 9
    maxz = 2
    view = 2
/turf
    icon = 'floor.dmi'
    var/atom/movable/lighting_object/lighting_object
/atom/movable/lighting_object
    icon = 'turf-light.dmi'
    invisibility = 60
    var/turf/affected_turf
/obj/effect/overlay/gas
    icon = 'atmos.dmi'
    icon_state = "water_vapor"
    mouse_opacity = 0
/obj/effect/overlay/gas/New()
    ..()
    var/mutable_appearance/blocker = mutable_appearance('atmos.dmi', "water_vapor")
    overlays += blocker
/obj/effect/overlay/plasma
    icon = 'atmos.dmi'
    icon_state = "plasma"
    mouse_opacity = 0
/obj/effect/overlay/clickable
    icon = 'atmos.dmi'
    mouse_opacity = 1
/obj/effect/overlay/ghost_only
    icon = 'atmos.dmi'
    mouse_opacity = 0
    invisibility = 60
/obj/effect/overlay/mirror
    icon = 'atmos.dmi'
    mouse_opacity = 0
    render_source = "*secret_target"
/obj/secret
    icon = 'secret.dmi'
/mob/Login()
    ..()
    loc = locate(5, 5, 2)
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let attach = |vm: &mut Vm, parent, child| {
        let list = vm.get_var(&Value::Ref(parent), "vis_contents").unwrap();
        vm.call_value_method(list, "Add", vec![Value::Ref(child)]).unwrap();
    };
    let own_light = |vm: &mut Vm, turf| {
        let id = vm.instantiate(vm.find_type("/atom/movable/lighting_object").unwrap()).unwrap();
        vm.set_var(&Value::Ref(turf), "lighting_object", Value::Ref(id)).unwrap();
        vm.set_var(&Value::Ref(id), "affected_turf", Value::Ref(turf)).unwrap();
        attach(vm, turf, id);
        id
    };

    let gas = vm.instantiate(vm.find_type("/obj/effect/overlay/gas").unwrap()).unwrap();
    let plasma = vm.instantiate(vm.find_type("/obj/effect/overlay/plasma").unwrap()).unwrap();
    let clickable = vm.instantiate(vm.find_type("/obj/effect/overlay/clickable").unwrap()).unwrap();
    let ghost_only = vm.instantiate(vm.find_type("/obj/effect/overlay/ghost_only").unwrap()).unwrap();
    let mirror = vm.instantiate(vm.find_type("/obj/effect/overlay/mirror").unwrap()).unwrap();
    let carrier_contents = vm.instantiate(vm.find_type("/obj/effect/overlay/gas").unwrap()).unwrap();
    let carrier_vis = vm.instantiate(vm.find_type("/obj/effect/overlay/gas").unwrap()).unwrap();
    let carrier_overlay_rs = vm.instantiate(vm.find_type("/obj/effect/overlay/gas").unwrap()).unwrap();
    let located_gas = vm.instantiate(vm.find_type("/obj/effect/overlay/gas").unwrap()).unwrap();
    let secret = vm.instantiate(vm.find_type("/obj/secret").unwrap()).unwrap();
    let secret_in_carrier = vm.instantiate(vm.find_type("/obj/secret").unwrap()).unwrap();
    vm.relocate(secret_in_carrier, Some(carrier_contents));
    attach(&mut vm, carrier_vis, secret);
    let ov_list = vm.get_var(&Value::Ref(carrier_overlay_rs), "overlays").unwrap();
    vm.call_value_method(ov_list, "Add", vec![Value::Ref(mirror)]).unwrap();

    // Top edge row y = 8 for eye at (5, 5, 2) with view = 2 (rx=2, ry=2) and step_y > 0: x in 3..=7.
    let t_sand = *vm.grid.get(&(3, 8, 2)).unwrap(); // light + gas
    let t_multi_gas = *vm.grid.get(&(4, 8, 2)).unwrap(); // gas + light + plasma (order-independent)
    let t_gas_only = *vm.grid.get(&(5, 8, 2)).unwrap(); // gas without lighting_object
    let t_openspace = *vm.grid.get(&(6, 8, 2)).unwrap(); // light + lower-Z turf (must NOT leak!)
    let t_ghost_ov = *vm.grid.get(&(7, 8, 2)).unwrap(); // light + invisibility=60 overlay

    own_light(&mut vm, t_sand);
    attach(&mut vm, t_sand, gas);

    attach(&mut vm, t_multi_gas, gas);
    own_light(&mut vm, t_multi_gas);
    attach(&mut vm, t_multi_gas, plasma);

    attach(&mut vm, t_gas_only, gas);

    let lower_turf = *vm.grid.get(&(6, 8, 1)).unwrap();
    let lower_secret = vm.instantiate(vm.find_type("/obj/secret").unwrap()).unwrap();
    vm.relocate(lower_secret, Some(lower_turf));
    own_light(&mut vm, t_openspace);
    attach(&mut vm, t_openspace, lower_turf);

    own_light(&mut vm, t_ghost_ov);
    attach(&mut vm, t_ghost_ov, ghost_only);

    // Bottom edge row y = 2 for step_y < 0: x in 3..=7 — all unsafe overlays must be rejected.
    let b_clickable = *vm.grid.get(&(3, 2, 2)).unwrap();
    let b_mirror = *vm.grid.get(&(4, 2, 2)).unwrap();
    let b_contents = *vm.grid.get(&(5, 2, 2)).unwrap();
    let b_vis = *vm.grid.get(&(6, 2, 2)).unwrap();
    let b_overlay = *vm.grid.get(&(7, 2, 2)).unwrap();
    // East edge column x = 8 for step_x > 0: world-located gas overlay must be rejected.
    let e_located = *vm.grid.get(&(8, 5, 2)).unwrap();
    vm.relocate(located_gas, Some(e_located));
    own_light(&mut vm, e_located);
    attach(&mut vm, e_located, located_gas);
    for (turf, bad) in [
        (b_clickable, clickable),
        (b_mirror, mirror),
        (b_contents, carrier_contents),
        (b_vis, carrier_vis),
        (b_overlay, carrier_overlay_rs),
    ] {
        own_light(&mut vm, turf);
        attach(&mut vm, turf, bad);
    }

    use crate::net::{self, NetEvent};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, atomic::AtomicU64};
    use std::time::Duration;

    let (events, recv) = channel();
    let addr = (0..5).find_map(|_| {
        let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1))).ok().map(|_| addr)
    }).expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    let (mut ws, _) = tungstenite::client(
        format!("ws://{addr}/?key=MoonWalker&view=full&edge=guard"),
        stream,
    ).unwrap();
    let NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else {
        panic!("expected login");
    };
    let client = vm.connect(&login, out);
    let mob = vm.client_mob(client).unwrap();

    let mut read_view = |vm: &mut Vm| -> serde_json::Value {
        vm.send_views();
        loop {
            let line = ws.read().unwrap().into_text().unwrap();
            let msg: serde_json::Value = serde_json::from_str(&line).unwrap();
            if msg["t"] == "view" || msg["t"] == "view_delta" {
                break msg;
            }
        }
    };
    let guard_set = |msg: &serde_json::Value| -> crate::fast::HashSet<u32> {
        msg["edgeGuard"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|id| id.as_u64().unwrap() as u32)
            .collect()
    };

    // Stepping North (+12px): t_sand, t_multi_gas, t_gas_only must be published; t_openspace & t_ghost_ov rejected.
    assert!(vm.set_player_step(mob, 0.0, 12.0));
    let north = read_view(&mut vm);
    let north_guard = guard_set(&north);
    assert!(north_guard.contains(&t_sand.0), "turf with lighting_object + water_vapor gas overlay must publish in edgeGuard");
    assert!(north_guard.contains(&t_multi_gas.0), "turf with multiple gas overlays must publish in edgeGuard");
    assert!(north_guard.contains(&t_gas_only.0), "turf with nullspace gas overlay alone must publish in edgeGuard");
    assert!(!north_guard.contains(&t_openspace.0), "openspace turf referencing lower-Z turf must be rejected from edgeGuard");
    assert!(!north_guard.contains(&t_ghost_ov.0), "invisibility=60 overlay must not publish when see_invisible=0");
    assert!(!north.to_string().contains("secret.dmi"), "must never leak secret atom from lower-Z turf");
    let sand_row = north["atoms"].as_array().unwrap().iter().find(|r| r[0] == t_sand.0).unwrap().to_string();
    assert!(sand_row.contains("turf-light.dmi") && sand_row.contains("atmos.dmi"));

    // With see_invisible >= 60, the nullspace ghost_only overlay becomes visible and allowed.
    vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(60.0)).unwrap();
    let north_see = read_view(&mut vm);
    assert!(guard_set(&north_see).contains(&t_ghost_ov.0));
    assert!(!guard_set(&north_see).contains(&t_openspace.0));

    // Stepping South (-12px): every unsafe nullspace overlay variant must be rejected.
    assert!(vm.set_player_step(mob, 0.0, -12.0));
    let south = read_view(&mut vm);
    let south_guard = guard_set(&south);
    for (label, turf) in [
        ("clickable", b_clickable),
        ("render_source mirror", b_mirror),
        ("non-empty contents", b_contents),
        ("nested vis_contents", b_vis),
        ("render_source in overlays", b_overlay),
    ] {
        assert!(!south_guard.contains(&turf.0), "{label} overlay must be rejected from edgeGuard");
    }
    assert!(!south.to_string().contains("secret.dmi"));

    // Stepping East (+12px): world-located overlay (loc != null) must be rejected.
    assert!(vm.set_player_step(mob, 12.0, 0.0));
    let east = read_view(&mut vm);
    assert!(!guard_set(&east).contains(&e_located.0), "world-located vis_contents child must be rejected from edgeGuard");
}

fn check(vm: &mut Vm, peers: &mut [Peer]) {
    vm.send_views();
    for peer in peers {
        let fresh = frame(vm, peer.id);
        let wires: Vec<_> = peer.rx.try_iter().filter(|s| s.starts_with("{\"t\":\"view")).collect();
        if peer.previous.as_ref() == Some(&fresh) {
            assert!(wires.is_empty(), "unchanged stream emitted {wires:?}");
        } else {
            assert_eq!(wires, vec![packet(peer.previous.as_ref().filter(|_| peer.delta), &fresh, Some(vm.time))]);
        }
        peer.previous = Some(fresh);
    }
}

#[test]
fn override_image_keeps_its_locs_pixel_anchor_through_a_fade() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("fade.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
/obj/tree
    icon = 'tree64.dmi'
    pixel_x = -16
    pixel_y = -8
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
    var/obj/tree/T = new(loc)
    var/image/I = image(icon = T.icon, loc = T)
    I.override = 1
    I.alpha = 128
    client.images += I
    animate(I, alpha = 64, time = 10)
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let peer = join(&mut vm, "Viewer", false);
    let image_row = |vm: &mut Vm| {
        vm.send_views();
        let packet = peer.rx.try_iter().find(|wire| wire.starts_with("{\"t\":\"view\"")).unwrap();
        let view: serde_json::Value = serde_json::from_str(&packet).unwrap();
        let rows = view["atoms"].as_array().unwrap();
        let image = rows.iter().find(|r| r.get(7).is_some()).unwrap();
        assert!(!rows.iter().any(|r| r[0] == image[7]));
        image.clone()
    };
    let row = image_row(&mut vm);
    assert_eq!((row[8].as_f64(), row[9].as_f64()), (Some(-16.), Some(-8.)));
    assert!(row[5]["an"].is_array());
    let img = Value::Ref(ObjId(row[0].as_u64().unwrap() as u32));
    vm.set_var(&img, "pixel_x", Value::Num(5.)).unwrap();
    let row = image_row(&mut vm);
    assert_eq!(row[8].as_f64().unwrap() + row[5]["x"].as_f64().unwrap(), -11.);
    let loc = Value::Ref(ObjId(row[7].as_u64().unwrap() as u32));
    vm.set_var(&loc, "pixel_w", Value::Num(4.)).unwrap();
    vm.set_var(&loc, "pixel_z", Value::Num(-2.)).unwrap();
    let row = image_row(&mut vm);
    assert_eq!((row[8].as_f64(), row[9].as_f64()), (Some(-12.), Some(-10.)));
    vm.set_var(&loc, "step_x", Value::Num(3.)).unwrap();
    vm.set_var(&loc, "step_y", Value::Num(2.)).unwrap();
    let row = image_row(&mut vm);
    assert_eq!((row[8].as_f64(), row[9].as_f64()), (Some(-9.), Some(-8.)));
}

#[test]
fn flick_is_one_cue_and_balloon_steps_share_the_initial_view_clock() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("effects.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
/obj/door
    icon = 'first.dmi'
    icon_state = "closed"
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
    var/obj/door/D = new(loc)
    flick("opening", D)
    D.icon = 'second.dmi'
    D.icon_state = "open"
    D.overlays += "light"
    var/image/I = image(loc = D)
    I.maptext = "balloon"
    I.alpha = 0
    client.images += I
    animate(I, pixel_y = 38, time = 20)
    animate(alpha = 255, time = 2, flags = ANIMATION_PARALLEL)
    animate(alpha = 0, time = 18)
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let peer = join(&mut vm, "Effects", true);
    vm.tick_count = 1; // Do not rely on the periodic clock for a freshly joined client.
    vm.tick();
    let messages: Vec<serde_json::Value> = peer.rx.try_iter()
        .map(|wire| serde_json::from_str(&wire).unwrap()).collect();
    let clock = messages.iter().position(|m| m["t"] == "clock").unwrap();
    let view = messages.iter().position(|m| m["t"] == "view").unwrap();
    let cue = messages.iter().position(|m| m["t"] == "flick").unwrap();
    assert!(clock < view && view < cue);
    let rows = messages[view]["atoms"].as_array().unwrap();
    let door = rows.iter().find(|row| row[5]["s"] == "open").unwrap();
    let image = rows.iter().find(|row| row[5]["mt"] == "balloon").unwrap();
    assert_eq!(door[5]["i"], "second.dmi");
    assert_eq!(door[5]["o"][0]["s"], "light");
    assert_eq!(messages[cue], serde_json::json!({
        "t": "flick", "id": door[0], "kind": "state", "value": "opening", "icon": "first.dmi",
    }));
    assert_eq!(messages.iter().filter(|m| m["t"] == "flick").count(), 1);
    let tracks = image[5]["an"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0]["s"], tracks[1]["s"]);
    assert_eq!(tracks[0]["st"], serde_json::json!([{"t": 20, "v": [["y", 0, 38]]}]));
    assert_eq!(tracks[1]["st"], serde_json::json!([
        {"t": 2, "v": [["a", 0, 255]]},
        {"t": 18, "v": [["a", 255, 0]]},
    ]));
    vm.tick();
    assert!(peer.rx.try_iter().all(|wire| !wire.contains("\"t\":\"flick\"")));
}

#[test]
fn flick_suppresses_missing_dmi_state_but_delivers_existing_state() {
    use crate::icons::{encode_dmi, Icon, Sprite};

    let dir = tempfile::tempdir().unwrap();
    let ghost_dmi = Icon {
        w: 4,
        h: 4,
        states: vec![
            ("dnr".to_string(), Sprite::empty(4, 4)),
            ("orbit".to_string(), Sprite::empty(4, 4)),
            ("orbit_anim".to_string(), Sprite::empty(4, 4)),
        ],
    };
    let dmi_bytes = encode_dmi(&ghost_dmi).unwrap();
    std::fs::write(dir.path().join("screen_ghost.dmi"), &dmi_bytes).unwrap();

    let dme = dir.path().join("ghost_flick.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
/obj/screen/ghost
    icon = 'screen_ghost.dmi'
/obj/screen/ghost/dnr
    icon_state = "dnr"
    screen_loc = "1,1"
/obj/screen/ghost/orbit
    icon_state = "orbit"
    screen_loc = "2,1"
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
    var/obj/screen/ghost/dnr/D = new
    var/obj/screen/ghost/orbit/O = new
    client.screen += list(D, O)
    flick("dnr_anim", D)
    flick("orbit_anim", O)
"#,
    )
    .unwrap();

    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let peer = join(&mut vm, "Ghost", true);
    vm.tick_count = 1;
    vm.tick();
    let flicks: Vec<serde_json::Value> = peer
        .rx
        .try_iter()
        .map(|wire| serde_json::from_str::<serde_json::Value>(&wire).unwrap())
        .filter(|m| m["t"] == "flick")
        .collect();
    assert_eq!(
        flicks.len(),
        1,
        "missing dnr_anim state must be suppressed while valid orbit_anim is sent: {flicks:?}"
    );
    assert_eq!(flicks[0]["kind"], "state");
    assert_eq!(flicks[0]["value"], "orbit_anim");
    assert_eq!(flicks[0]["icon"], "screen_ghost.dmi");
}

#[test]
fn ray_view_keeps_inside_wall_corners_without_seeing_past_them() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("corners.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 11
    maxy = 11
    maxz = 1
/obj/door
    opacity = 1
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let tile = |vm: &Vm, x, y| *vm.grid.get(&(x, y, 1)).unwrap();
    let opacity = |vm: &mut Vm, x, y, value| {
        vm.set_var(&Value::Ref(tile(vm, x, y)), "opacity", Value::Num(value)).unwrap();
    };
    // DreamSeeker 516.1694 displays all four corners of an enclosed room,
    // including decals and objects on the wall tiles. Nothing beyond is visible.
    for y in 3..=9 {
        for x in 5..=8 {
            if x == 5 || x == 8 || y == 3 || y == 9 {
                opacity(&mut vm, x, y, 1.);
            }
        }
    }
    let idx = |x: usize, y: usize| (y - 1) * 11 + x - 1;
    let mask = |vm: &Vm| vm.ray_line_of_sight(6, 6, 1, 5, 5, [0, 0], [0, 0]).0;
    let room = mask(&vm);
    for y in 1..=11 {
        for x in 1..=11 {
            assert_eq!(room[idx(x, y)], (5..=8).contains(&x) && (3..=9).contains(&y), "{x},{y}");
        }
    }

    // Replace a wall with an opaque closed door. The adjacent inside wall corner
    // (doorjamb `(5, 9)` that holds pixel-offset airlock buttons) MUST stay visible
    // alongside the door, while tiles past the door (`(4, 9)`, `(4, 8)`) and clear
    // non-wall corners stay hidden (FB-324).
    let door = vm.instantiate(vm.find_type("/obj/door").unwrap()).unwrap();
    vm.relocate(door, Some(tile(&vm, 5, 8)));
    opacity(&mut vm, 5, 8, 0.);
    let with_door = mask(&vm);
    assert!(with_door[idx(5, 9)], "doorjamb wall next to closed opaque door must remain visible");
    assert!(!with_door[idx(4, 9)], "wall past closed door must stay hidden");
    assert!(!with_door[idx(4, 8)], "floor past closed door must stay hidden");
    opacity(&mut vm, 5, 8, 1.);
    assert!(mask(&vm)[idx(5, 9)]);
    opacity(&mut vm, 5, 9, 0.);
    assert!(!mask(&vm)[idx(5, 9)], "a clear tile between touching walls stays hidden");
}

#[test]
fn shadow_mask_tracks_authorized_los_without_hidden_rows_or_ghost_shading() {
    use crate::net::{self, NetEvent};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, atomic::AtomicU64};
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("shadow.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 7
    maxy = 5
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
/obj/structure/probe
    icon = 'secret.dmi'
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let wall = *vm.grid.get(&(4, 3, 1)).unwrap();
    let hidden = *vm.grid.get(&(5, 3, 1)).unwrap();
    let secret = vm.instantiate(vm.find_type("/obj/structure/probe").unwrap()).unwrap();
    vm.relocate(secret, Some(hidden));
    let wall_opacity = |vm: &mut Vm, value| vm.set_var(&Value::Ref(wall), "opacity", Value::Num(value)).unwrap();
    wall_opacity(&mut vm, 1.);
    let (events, recv) = channel();
    let addr = (0..5).find_map(|_| {
        let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1))).ok().map(|_| addr)
    }).unwrap();
    let timeout = Duration::from_secs(4);
    let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    let (mut ws, _) = tungstenite::client(
        format!("ws://{addr}/?key=Shadow&view=delta&sight=shade&appearances=cache&order=runs"), stream,
    ).unwrap();
    let NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else { panic!("expected login") };
    let client = vm.connect(&login, out);
    let mob = vm.client_mob(client).unwrap();
    let mut read_view = || loop {
        let line = ws.read().unwrap().into_text().unwrap();
        let msg: serde_json::Value = serde_json::from_str(&line).unwrap();
        if msg["t"] == "view" || msg["t"] == "view_delta" { break msg; }
    };

    vm.send_views();
    let full = read_view();
    assert_eq!(full["t"], "view");
    let mask = full["sightShade"].as_str().unwrap();
    let opaque_mask = full["sightOpaque"].as_str().unwrap();
    // In the 5-by-5 map window, (4,3) is bit 13 (opaque wall) and (5,3) is bit 14 (hidden).
    let bits = char::from(mask.as_bytes()[3]).to_digit(16).unwrap();
    assert_eq!(bits & 0b0110, 0b0100);
    let opaque_bits = char::from(opaque_mask.as_bytes()[3]).to_digit(16).unwrap();
    assert_eq!(opaque_bits & 0b0110, 0b0010);
    assert!(full["sightFlags"].is_null());
    assert!(!full.to_string().contains("secret.dmi"));
    assert!(!vm.view_contains(client, secret));

    wall_opacity(&mut vm, 0.);
    vm.send_views();
    let opened = read_view();
    assert_eq!(opened["t"], "view_delta");
    assert_eq!(opened["sightShade"], "0000000");
    assert_eq!(opened["sightOpaque"], "0000000");
    assert!(vm.view_contains(client, secret));
    assert!(opened.to_string().contains("\"surface\":true"));

    wall_opacity(&mut vm, 1.);
    vm.send_views();
    assert_eq!(read_view()["sightShade"], mask);

    for (flags, reveals_secret, keeps_fog) in [
        (SEE_MOBS, false, true),
        (SEE_OBJS, true, true),
        (SEE_TURFS, false, true),
        (SEE_MOBS | SEE_OBJS, true, true),
        (SEE_MOBS | SEE_OBJS | SEE_TURFS, true, false),
        (SEE_THRU, true, false),
    ] {
        vm.set_var(&Value::Ref(mob), "sight", Value::Num(flags as f32)).unwrap();
        vm.send_views();
        let msg = read_view();
        assert_eq!(msg["sightFlags"], flags);
        assert_eq!(vm.view_contains(client, secret), reveals_secret, "flags={flags}");
        if keeps_fog {
            assert_eq!(msg["sightShade"], mask, "flags={flags}");
            assert_eq!(msg["sightOpaque"], opaque_mask, "flags={flags}");
        } else {
            assert!(msg["sightShade"].is_null(), "flags={flags}");
            assert!(msg["sightOpaque"].is_null(), "flags={flags}");
        }
    }
}

#[test]
fn zero_loop_two_step_animation_uses_the_stock_one_shot_wire_count() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("animation.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1
/obj/probe
    icon = 'probe.dmi'
/mob/Login()
    ..()
    loc = locate(1, 1, 1)
    for(var/loops in list(0, 1, 2, -1))
        var/obj/probe/P = new(loc)
        P.name = "probe [loops]"
        animate(P, transform = matrix()*1.1, time = 1.5, loop = loops)
        animate(transform = null, time = 2)
    var/obj/probe/P = new(loc)
    P.name = "probe default"
    animate(P, transform = matrix()*1.1, time = 1.5)
    animate(transform = null, time = 2)
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let peer = join(&mut vm, "Loops", true);
    vm.send_views();
    let messages: Vec<serde_json::Value> = peer.rx.try_iter()
        .map(|wire| serde_json::from_str(&wire).unwrap()).collect();
    let view = messages.iter().find(|m| m["t"] == "view").unwrap();
    let rows = view["atoms"].as_array().unwrap();
    for (name, count) in [("probe 0", 1), ("probe 1", 1), ("probe 2", 2), ("probe -1", -1), ("probe default", 1)] {
        let row = rows.iter().find(|row| row[4] == name).unwrap();
        assert_eq!(row[5]["an"][0]["l"], count, "{name}");
        assert_eq!(row[5]["an"][0]["st"].as_array().unwrap().len(), 2, "{name}");
    }
}

#[test]
fn wire_matches_fresh_full_and_delta_across_mutations_and_resync() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("view.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 6
    maxy = 3
    maxz = 2
    view = 2
/turf
    name = "floor"
    icon = 'floor.dmi'
/turf/replacement
    icon_state = "replacement"
/obj/piece
    icon = 'piece.dmi'
    icon_state = "a"
    glide_size = 2
    proc/decorate()
        filters = list(filter(type = "outline", size = 1))
        overlays = list("one")
        underlays = list("low")
    proc/pause_frame()
        animate(src, time = 3)
    proc/pulse()
        animate(src, pixel_x = 4, time = 3)
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
"#,
    )
    .unwrap();
    let catalogs = dir.path().join("i18n");
    std::fs::create_dir(&catalogs).unwrap();
    std::fs::write(catalogs.join("zh.json"), r#"{"names":{"/turf":"地板"}}"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), crate::i18n::load_dir(&catalogs));
    vm.boot(&[]).unwrap();
    let mut peers = [join(&mut vm, "Delta", true), join(&mut vm, "Full", false)];
    let owner = peers[0].id;
    let ty = vm.find_type("/obj/piece").unwrap();
    let target = vm.instantiate(ty).unwrap();
    let child = vm.instantiate(ty).unwrap();
    let grandchild = vm.instantiate(ty).unwrap();
    let hud = vm.instantiate(ty).unwrap();
    let img = vm.instantiate(vm.find_type("/image").unwrap()).unwrap();
    let turf = *vm.grid.get(&(2, 2, 1)).unwrap();
    vm.relocate(target, Some(turf));
    let set = |vm: &mut Vm, id, k, v| vm.set_var(&Value::Ref(id), k, v).unwrap();
    // The wide visible object's extra tile is behind the wall. The other
    // wide object's anchor is behind the wall even though its extra tile
    // reaches into the visible doorway. Match the uncached wire in both cases.
    let doorway = *vm.grid.get(&(3, 2, 1)).unwrap();
    let visible_anchor = *vm.grid.get(&(3, 1, 1)).unwrap();
    let visible_extra = *vm.grid.get(&(4, 1, 1)).unwrap();
    let hidden_anchor = *vm.grid.get(&(4, 2, 1)).unwrap();
    let wide_visible = vm.instantiate(ty).unwrap();
    let wide_hidden = vm.instantiate(ty).unwrap();
    set(&mut vm, wide_visible, "bound_width", Value::Num(64.0));
    vm.relocate(wide_visible, Some(visible_anchor));
    set(&mut vm, wide_hidden, "bound_width", Value::Num(64.0));
    set(&mut vm, wide_hidden, "bound_x", Value::Num(-32.0));
    vm.relocate(wide_hidden, Some(hidden_anchor));
    assert!(vm.ext.bound_locs[&wide_visible].contains(&visible_extra));
    assert!(vm.ext.bound_locs[&wide_hidden].contains(&doorway));
    check(&mut vm, &mut peers);
    set(&mut vm, doorway, "opacity", Value::Num(1.0));
    check(&mut vm, &mut peers);
    for peer in &peers {
        let rows = &peer.previous.as_ref().unwrap().atoms;
        assert_eq!(rows.iter().filter(|(id, _)| *id == wide_visible).count(), 1);
        assert!(!rows.iter().any(|(id, _)| *id == wide_hidden));
    }
    set(&mut vm, doorway, "opacity", Value::Num(0.0));
    check(&mut vm, &mut peers);
    assert!(peers.iter().all(|peer| peer.previous.as_ref().unwrap().atoms.iter().any(|(id, _)| *id == wide_hidden)));
    vm.delete(wide_visible).unwrap();
    vm.delete(wide_hidden).unwrap();
    check(&mut vm, &mut peers);
    let item = |vm: &mut Vm, id, k| match vm.get_var(&Value::Ref(id), k).unwrap() {
        Value::List(l) => l.borrow().items[0].as_ref().unwrap(),
        _ => panic!("missing list"),
    };
    // Write through the alias without bumping the owner's appearance revision,
    // while maintaining the VM's stored references across the raw list edit.
    let replace_item = |vm: &mut Vm, list: &crate::value::ListRef, value: Value| {
        vm.gc_list_retain_item(list, &value);
        let previous = std::mem::replace(&mut list.borrow_mut().items[0], value);
        vm.gc_list_release_item(list, &previous);
        previous
    };
    // Exercise each change starting with a revision-only world row. A fresh
    // serialization after every write catches an incorrectly retained handle.
    check(&mut vm, &mut peers);
    for (k, value) in [
        ("icon", Value::cached_resource("changed.dmi")),
        ("icon_state", Value::str("b")),
        ("dir", Value::Num(4.)),
        ("color", Value::str("#102030")),
        ("alpha", Value::Num(128.)),
        ("pixel_x", Value::Num(3.)),
        ("pixel_y", Value::Num(-2.)),
        ("name", Value::str("new name")),
        ("layer", Value::Num(3.)),
        ("plane", Value::Num(4.)),
        ("maptext", Value::str("label")),
        ("glide_size", Value::Num(4.)),
        ("animate_movement", Value::Num(0.)),
        ("animate_movement", Value::Num(1.)),
        ("invisibility", Value::Num(101.)),
        ("invisibility", Value::Num(0.)),
    ] {
        set(&mut vm, target, k, value);
        check(&mut vm, &mut peers);
    }
    // Starting a timed step can add a track without writing any visual var.
    let rev = vm.obj(target).unwrap().vars.rev();
    vm.call_proc(Value::Ref(target), "pause_frame", vec![], Value::Null).unwrap();
    assert_eq!(vm.obj(target).unwrap().vars.rev(), rev);
    check(&mut vm, &mut peers);
    vm.time += 4.0;
    check(&mut vm, &mut peers);
    let fresh = vm.instantiate(vm.find_type("/turf/replacement").unwrap()).unwrap();
    vm.replace_turf(turf, fresh);
    check(&mut vm, &mut peers);
    let alias = vm.get_var(&Value::Ref(target), "overlays").unwrap();
    vm.call_value_method(alias.clone(), "Add", vec![Value::str("overlay")]).unwrap();
    check(&mut vm, &mut peers);
    vm.call_value_method(alias, "Cut", vec![]).unwrap();
    check(&mut vm, &mut peers);
    for (parent, kid) in [(target, child), (child, grandchild)] {
        let l = vm.get_var(&Value::Ref(parent), "vis_contents").unwrap();
        vm.call_value_method(l, "Add", vec![Value::Ref(kid)]).unwrap();
    }
    vm.call_proc(Value::Ref(grandchild), "decorate", vec![], Value::Null).unwrap();
    set(&mut vm, hud, "screen_loc", Value::str("1,1"));
    set(&mut vm, owner, "screen", Value::list(vec![Value::Ref(hud)]));
    set(&mut vm, img, "icon", Value::cached_resource("private.dmi"));
    set(&mut vm, img, "loc", Value::Ref(target));
    set(&mut vm, owner, "images", Value::list(vec![Value::Ref(img)]));
    check(&mut vm, &mut peers);
    // An interned child can be explicitly deleted. Keep the parent and its
    // overlay list unchanged across the deletion to exercise the child proof.
    let icon = Value::cached_resource("short-lived.dmi");
    let overlay = vm.to_appearance(&icon).unwrap();
    let Value::List(ov) = vm.get_var(&Value::Ref(hud), "overlays").unwrap() else { panic!() };
    vm.call_value_method(Value::List(ov.clone()), "Add", vec![overlay.clone()]).unwrap();
    check(&mut vm, &mut peers);
    vm.delete(overlay.as_ref().unwrap()).unwrap();
    check(&mut vm, &mut peers);
    set(&mut vm, img, "icon_state", Value::str("private update"));
    check(&mut vm, &mut peers);
    // A filter-list alias can replace an element without changing the length.
    let Value::List(filters) = vm.get_var(&Value::Ref(grandchild), "filters").unwrap() else { panic!() };
    let saved = replace_item(&mut vm, &filters, Value::Null);
    check(&mut vm, &mut peers);
    replace_item(&mut vm, &filters, saved);
    check(&mut vm, &mut peers);
    let original = vm.clients[&owner].last_snapshot.as_ref().unwrap().atoms.previous(target, 0).unwrap().clone();
    assert!(peers[0].previous.as_ref().unwrap().atoms.iter().any(|(id, _)| *id == img));
    assert!(!peers[1].previous.as_ref().unwrap().atoms.iter().any(|(id, _)| *id == img));
    check(&mut vm, &mut peers);
    assert!(Rc::ptr_eq(
        &original,
        vm.clients[&owner].last_snapshot.as_ref().unwrap().atoms.previous(target, 0).unwrap()
    ));

    // Same-length replacement through a live alias without a parent revision.
    for (k, text) in [("overlays", "two"), ("underlays", "new")] {
        let Value::List(list) = vm.get_var(&Value::Ref(grandchild), k).unwrap() else { panic!() };
        replace_item(&mut vm, &list, Value::str(text));
        check(&mut vm, &mut peers);
    }
    let Value::List(vis) = vm.get_var(&Value::Ref(child), "vis_contents").unwrap() else { panic!() };
    let saved = replace_item(&mut vm, &vis, Value::Ref(img));
    check(&mut vm, &mut peers);
    set(&mut vm, img, "pixel_y", Value::Num(6.0));
    check(&mut vm, &mut peers);
    replace_item(&mut vm, &vis, saved);
    check(&mut vm, &mut peers);
    let filter = item(&mut vm, grandchild, "filters");
    set(&mut vm, filter, "size", Value::Num(5.0));
    check(&mut vm, &mut peers);
    // Changing the icon behind a filter keeps both owner revisions intact.
    let mask = vm.instantiate(vm.find_type("/icon").unwrap()).unwrap();
    vm.icon_init(mask, &[Value::cached_resource("first-mask.dmi")]).unwrap();
    vm.gc_assign_own_sym(filter, sym::ICON, Value::Ref(mask));
    check(&mut vm, &mut peers);
    let filter_rev = vm.obj(filter).unwrap().vars.rev();
    vm.icon_init(mask, &[Value::cached_resource("second-mask.dmi")]).unwrap();
    assert_eq!(vm.obj(filter).unwrap().vars.rev(), filter_rev);
    check(&mut vm, &mut peers);
    let particles = vm.instantiate(vm.find_type("/particles").unwrap()).unwrap();
    set(&mut vm, grandchild, "particles", Value::Ref(particles));
    check(&mut vm, &mut peers);
    set(&mut vm, particles, "count", Value::Num(13.0));
    check(&mut vm, &mut peers);
    for (k, v) in [
        ("dir", Value::Num(8.0)),
        ("color", Value::str("#112233")),
        ("alpha", Value::Num(117.0)),
        ("layer", Value::Num(8.0)),
        ("plane", Value::Num(-4.0)),
        ("pixel_z", Value::Num(3.0)),
        ("pixel_w", Value::Num(2.0)),
        ("maptext", Value::str("quoted \"glyph\"")),
        ("render_source", Value::str("*input")),
        ("render_target", Value::str("*output")),
    ] {
        set(&mut vm, grandchild, k, v);
        check(&mut vm, &mut peers);
    }
    let matrix = vm.new_matrix([1.0, 0.4, 0.0, 0.0, 1.0, 0.0]).unwrap();
    set(&mut vm, child, "transform", matrix);
    check(&mut vm, &mut peers);
    vm.call_proc(Value::Ref(target), "pulse", vec![], Value::Null).unwrap();
    check(&mut vm, &mut peers);
    vm.time += 10.0;
    check(&mut vm, &mut peers);
    set(&mut vm, img, "override", Value::Num(1.0));
    check(&mut vm, &mut peers);
    assert!(!peers[0].previous.as_ref().unwrap().atoms.iter().any(|(id, _)| *id == target));
    assert!(peers[1].previous.as_ref().unwrap().atoms.iter().any(|(id, _)| *id == target));
    set(&mut vm, target, "glide_size", Value::Num(7.0));
    // A previously eligible HUD row can lose screen_loc, or remain visible
    // without it solely as a plane master.
    set(&mut vm, hud, "screen_loc", Value::Null);
    check(&mut vm, &mut peers);
    set(&mut vm, hud, "appearance_flags", Value::Num(128.0));
    check(&mut vm, &mut peers);
    set(&mut vm, hud, "appearance_flags", Value::Num(0.0));
    check(&mut vm, &mut peers);
    set(&mut vm, hud, "screen_loc", Value::str("2,3"));
    set(&mut vm, hud, "name", Value::str("renamed"));
    check(&mut vm, &mut peers);
    set(&mut vm, target, "invisibility", Value::Num(50.0));
    let mob = vm.client_mob(owner).unwrap();
    set(&mut vm, mob, "see_invisible", Value::Num(50.0));
    check(&mut vm, &mut peers);
    let far = *vm.grid.get(&(6, 2, 2)).unwrap();
    vm.relocate(mob, Some(far));
    check(&mut vm, &mut peers);
    vm.relocate(target, Some(far));
    check(&mut vm, &mut peers);
    vm.handle_input(owner, r#"{"t":"locale","locale":"zh"}"#);
    peers[0].previous = None;
    check(&mut vm, &mut peers);
    // Replace the catalog at the same locale without resetting its connection.
    std::fs::write(catalogs.join("zh.json"), r#"{"names":{"/turf":"甲板"}}"#).unwrap();
    vm.catalogs = crate::i18n::load_dir(&catalogs);
    check(&mut vm, &mut peers);
    assert!(peers[0].previous.as_ref().unwrap().atoms.iter().any(|(_, row)| row.contains("甲板")));
    vm.clients.get_mut(&owner).unwrap().last_snapshot.take();
    peers[0].previous = None;
    check(&mut vm, &mut peers);
    vm.disconnect(owner);
    peers[0] = join(&mut vm, "Delta", true);
    check(&mut vm, &mut peers);
}

#[test]
fn shared_windows_replay_only_the_matching_previous_wire_state() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("public.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 5
    maxy = 3
    maxz = 1
    view = 1
/turf
    icon = 'floor.dmi'
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
/obj/wide
    icon = 'wide.dmi'
    bound_width = 64
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let mut peers = [join(&mut vm, "A", true), join(&mut vm, "B", true), join(&mut vm, "C", false)];
    let wide = vm.instantiate(vm.find_type("/obj/wide").unwrap()).unwrap();
    vm.relocate(wide, vm.grid.get(&(2, 2, 1)).copied());
    check(&mut vm, &mut peers);
    check(&mut vm, &mut peers);
    let a = &vm.clients[&peers[0].id].last_snapshot.as_ref().unwrap().atoms;
    let b = &vm.clients[&peers[1].id].last_snapshot.as_ref().unwrap().atoms;
    assert!(Rc::ptr_eq(a, b));
    assert_eq!(a.order.iter().filter(|r| r.id == wide).count(), 1);
    let mob = vm.client_mob(peers[0].id).unwrap();
    let other_mob = vm.client_mob(peers[1].id).unwrap();
    vm.set_var(&Value::Ref(mob), "step_x", Value::Num(5.0)).unwrap();
    vm.set_var(&Value::Ref(other_mob), "step_y", Value::Num(7.0)).unwrap();
    check(&mut vm, &mut peers);
    check(&mut vm, &mut peers);
    vm.set_var(&Value::Ref(mob), "step_x", Value::Num(0.0)).unwrap();
    check(&mut vm, &mut peers);
    vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(10.0)).unwrap();
    vm.set_var(&Value::Ref(wide), "invisibility", Value::Num(7.0)).unwrap();
    check(&mut vm, &mut peers);
    assert!(peers[0].previous.as_ref().unwrap().atoms.iter().any(|(id, _)| *id == wide));
    assert!(!peers[1].previous.as_ref().unwrap().atoms.iter().any(|(id, _)| *id == wide));
    for peer in &peers {
        let mob = vm.client_mob(peer.id).unwrap();
        vm.relocate(mob, vm.grid.get(&(3, 2, 1)).copied());
    }
    check(&mut vm, &mut peers);
    vm.set_var(&Value::Ref(wide), "invisibility", Value::Num(0.0)).unwrap();
    vm.set_var(&Value::Ref(wide), "step_x", Value::Num(3.0)).unwrap();
    vm.set_var(&Value::Ref(peers[1].id), "eye", Value::Ref(wide)).unwrap();
    check(&mut vm, &mut peers);
    for peer in &peers {
        let snap = vm.clients[&peer.id].last_snapshot.as_ref().unwrap();
        let ids: crate::fast::HashSet<_> = snap.atoms.order.iter().chain(&snap.screen.order).map(|r| r.id).collect();
        assert!(ids.iter().all(|id| vm.view_contains(peer.id, *id)));
        assert!(!vm.view_contains(peer.id, ObjId(u32::MAX)));
    }
}

#[test]
fn row_admission_limits_and_exact_fallback_preserve_wire() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("cap.dme");
    std::fs::write(&dme, "/obj/piece\n    icon = 'piece.dmi'\n").unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    let id = vm.instantiate(vm.find_type("/obj/piece").unwrap()).unwrap();
    let b = Rc::new(Budget::default());
    let mut builder = rows::Builder::default();
    let pos = Placement::World { x: 1, y: 2, z: 1, rank: 1, glide: None };
    let row = builder.row(&mut vm, id, pos, id, 0.0, None, &b).unwrap();
    assert!(b.bytes.get() > row.json.len());
    assert_eq!(b.rows.get(), 1);
    let hit = builder.row(&mut vm, id, pos, id, 0.0, Some(&row), &b).unwrap();
    assert!(Rc::ptr_eq(&row, &hit));
    let expected = hit.json.clone();
    drop((row, hit));
    assert_eq!(b.bytes.get(), 0);
    assert_eq!(b.rows.get(), 0);

    for (bytes, count) in [(rows::CACHE_BYTES - 1, 0), (0, rows::CACHE_ROWS)] {
        b.bytes.set(bytes);
        b.rows.set(count);
        let row = builder.row(&mut vm, id, pos, id, 0.0, None, &b).unwrap();
        assert!(!row.has_witness());
        assert_eq!(row.json, expected);
        assert_eq!((b.bytes.get(), b.rows.get()), (bytes, count));
    }
}

#[test]
fn pose_deltas_omit_unchanged_appearances_and_fallback_on_non_pose_edits() {
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, atomic::AtomicU64};
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("pose.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 8
    maxy = 8
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
/mob
    icon = 'mob.dmi'
    icon_state = "stand"
/obj/mover
    icon = 'box.dmi'
    icon_state = "closed"
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let mover = vm.instantiate(vm.find_type("/obj/mover").unwrap()).unwrap();
    vm.relocate(mover, vm.grid.get(&(4, 3, 1)).copied());

    let (events, recv) = channel();
    let addr = (0..5).find_map(|_| {
        let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1))).ok().map(|_| addr)
    }).expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    let (mut ws, _) = tungstenite::client(
        format!("ws://{addr}/?key=Pose&view=delta&appearances=cache&order=runs&poses=1"), stream,
    ).unwrap();
    let crate::net::NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else { panic!("expected login") };
    let _client = vm.connect(&login, out);
    vm.send_views();
    let mut read_view = || loop {
        let line = ws.read().unwrap().into_text().unwrap();
        let msg: serde_json::Value = serde_json::from_str(&line).unwrap();
        if msg["t"] == "view" || msg["t"] == "view_delta" { break msg; }
    };
    let initial = read_view();
    assert_eq!(initial["t"], "view");

    // Stepping, turning, changing glide and moving across a tile should use poses only.
    vm.set_var(&Value::Ref(mover), "step_x", Value::Num(12.0)).unwrap();
    vm.set_var(&Value::Ref(mover), "step_y", Value::Num(-4.0)).unwrap();
    vm.set_var(&Value::Ref(mover), "dir", Value::Num(4.0)).unwrap();
    vm.set_var(&Value::Ref(mover), "glide_size", Value::Num(6.0)).unwrap();
    vm.relocate(mover, vm.grid.get(&(5, 3, 1)).copied());
    vm.send_views();
    let step_msg = read_view();
    assert_eq!(step_msg["t"], "view_delta");
    assert_eq!(step_msg["atoms"].as_array().unwrap().len(), 0);
    assert_eq!(step_msg["poses"], serde_json::json!([[mover.0, 5, 3, 12, -4, 4, 6.0]]));

    // Resetting step back to 0 should still use poses (omitting step/x/y from wire appearance).
    vm.set_var(&Value::Ref(mover), "step_x", Value::Num(0.0)).unwrap();
    vm.set_var(&Value::Ref(mover), "step_y", Value::Num(0.0)).unwrap();
    vm.send_views();
    let reset_msg = read_view();
    assert_eq!(reset_msg["t"], "view_delta");
    assert_eq!(reset_msg["atoms"].as_array().unwrap().len(), 0);
    assert_eq!(reset_msg["poses"], serde_json::json!([[mover.0, 5, 3, 0, 0, 4, 6.0]]));

    // Non-pose edits (pixel_x or icon_state) must fall back to full changed atoms.
    vm.set_var(&Value::Ref(mover), "pixel_x", Value::Num(3.0)).unwrap();
    vm.set_var(&Value::Ref(mover), "icon_state", Value::Text(crate::text::Text::plain("open"))).unwrap();
    vm.send_views();
    let fallback_msg = read_view();
    assert_eq!(fallback_msg["t"], "view_delta");
    assert!(fallback_msg.get("poses").is_none());
    assert_eq!(fallback_msg["atoms"].as_array().unwrap().len(), 1);
    assert_eq!(fallback_msg["atoms"][0][0], mover.0);
}

#[test]
fn seethrough_vis_contents_override_image_resolves_to_parent() {
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, atomic::AtomicU64};
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("seethrough.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 8
    maxy = 8
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
/obj/vis_proxy
    icon = 'solid.dmi'
    render_target = "*vis_proxy"
/mob/giant
    icon = 'giant.dmi'
/mob/viewer
    icon = 'viewer.dmi'
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let giant = vm.instantiate(vm.find_type("/mob/giant").unwrap()).unwrap();
    vm.relocate(giant, vm.grid.get(&(4, 3, 1)).copied());
    let proxy = vm.instantiate(vm.find_type("/obj/vis_proxy").unwrap()).unwrap();
    vm.set_var(&Value::Ref(giant), "vis_contents", Value::list(vec![Value::Ref(proxy)])).unwrap();

    let (events, recv) = channel();
    let addr = (0..5).find_map(|_| {
        let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1))).ok().map(|_| addr)
    }).expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    let (mut ws, _) = tungstenite::client(
        format!("ws://{addr}/?key=Seer&view=delta"), stream,
    ).unwrap();
    let crate::net::NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else { panic!("expected login") };
    let client = vm.connect(&login, out);

    // Override image targeting the vis_contents child must resolve onto the giant's tile
    // and suppress the proxy inside giant's serialized vis_contents (`vi`).
    let ghost = vm.instantiate(vm.find_type("/image").unwrap()).unwrap();
    vm.set_var(&Value::Ref(ghost), "icon", Value::cached_resource("ghost.dmi")).unwrap();
    vm.set_var(&Value::Ref(ghost), "override", Value::Num(1.0)).unwrap();
    vm.set_var(&Value::Ref(ghost), "loc", Value::Ref(proxy)).unwrap();
    vm.set_var(&Value::Ref(client), "images", Value::list(vec![Value::Ref(ghost)])).unwrap();

    vm.send_views();
    let msg = loop {
        let line = ws.read().unwrap().into_text().unwrap();
        let msg: serde_json::Value = serde_json::from_str(&line).unwrap();
        if msg["t"] == "view" { break msg; }
    };
    let rows = msg["atoms"].as_array().unwrap();
    let giant_row = rows.iter().find(|r| r[0] == giant.0).expect("giant row missing");
    assert!(giant_row[5].get("vi").is_none(), "overridden vis_contents child should be excluded from parent row: {giant_row}");
    let ghost_row = rows.iter().find(|r| r[0] == ghost.0).expect("override image targeting vis_contents child should appear");
    assert_eq!(ghost_row[1], 4);
    assert_eq!(ghost_row[2], 3);
    assert_eq!(ghost_row[7], giant.0);
    assert_eq!(ghost_row[5]["i"], "ghost.dmi");
}

#[test]
fn turf_emits_area_overlays_and_invalidates_on_change() {
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, atomic::AtomicU64};
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("area_weather.dme");
    std::fs::write(&dme, r#"
/area/lavaland
    icon = 'areas.dmi'
    icon_state = "lava"
    invisibility = 20
    plane = -12
/turf/floor
    icon = 'floor.dmi'
    icon_state = "rock"
/obj/weather_mask
    icon = 'weather.dmi'
    icon_state = "mask"
    plane = -13
/mob
    icon = 'mob.dmi'
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 1
    turf = /turf/floor
    area = /area/lavaland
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
    let (mut ws, _) = tungstenite::client(
        format!("ws://{addr}/?key=Miner&view=delta"), stream,
    ).unwrap();
    let crate::net::NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else { panic!("expected login") };
    let _client = vm.connect(&login, out);

    let mut read_view = || loop {
        let line = ws.read().unwrap().into_text().unwrap();
        let msg: serde_json::Value = serde_json::from_str(&line).unwrap();
        if msg["t"] == "view" || msg["t"] == "view_delta" { break msg; }
    };

    // Initial view: area has invisibility=20 and no overlays, so turf omits area base sprite.
    vm.send_views();
    let v0 = read_view();
    let turf_id = vm.grid.get(&(3, 3, 1)).copied().unwrap();
    let area_id = vm.obj(turf_id).unwrap().loc.unwrap();
    let turf_row0 = v0["atoms"].as_array().unwrap().iter().find(|r| r[0] == turf_id.0).unwrap();
    assert!(turf_row0[5].get("o").is_none(), "idle invisible area should add no overlay: {turf_row0}");

    // Adding a weather overlay to /area must appear on cached turf rows and suppress area base icon.
    let mask = vm.instantiate(vm.find_type("/obj/weather_mask").unwrap()).unwrap();
    let ov_list = vm.get_var(&Value::Ref(area_id), "overlays").unwrap();
    vm.call_value_method(ov_list.clone(), "Add", vec![Value::Ref(mask)]).unwrap();
    vm.send_views();
    let v1 = read_view();
    assert!(v1["t"] == "view_delta" || v1["t"] == "view");
    let turf_row1 = v1["atoms"].as_array().unwrap().iter().find(|r| r[0] == turf_id.0).expect("turf row must invalidate when area.overlays changes");
    let area_ov = &turf_row1[5]["o"][0];
    assert!(area_ov.get("i").is_none(), "invisible area base icon must be suppressed: {area_ov}");
    assert_eq!(area_ov["m"], 0.0, "area overlay wrapper must be mouse-transparent: {area_ov}");
    assert_eq!(area_ov["o"][0]["i"], "weather.dmi");
    assert_eq!(area_ov["o"][0]["s"], "mask");
    assert_eq!(area_ov["o"][0]["p"], -13.0);

    // Removing the area overlay must invalidate again and drop the overlay.
    vm.call_value_method(ov_list, "Cut", vec![]).unwrap();
    vm.send_views();
    let v2 = read_view();
    let turf_row2 = v2["atoms"].as_array().unwrap().iter().find(|r| r[0] == turf_id.0).expect("turf row must invalidate when area.overlays clears");
    assert!(turf_row2[5].get("o").is_none(), "area overlay should clear: {turf_row2}");
}

#[test]
fn ray_shade_fast_walk_retains_prev_eye_tiles_for_one_tick() {
    use crate::load;
    use crate::net::{self, NetEvent};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::AtomicU64;
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("fast_walk_fog.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 7
    maxy = 7
    maxz = 1
    view = 2
/turf/floor
    icon = 'floor.dmi'
    icon_state = "floor"
    opacity = 0
/turf/wall
    icon = 'wall.dmi'
    icon_state = "wall"
    opacity = 1
/mob
    icon = 'mob.dmi'
    icon_state = "mob"
/world/New()
    ..()
    for (var/x = 1 to 7)
        for (var/y = 1 to 7)
            new /turf/floor(locate(x, y, 1))
    new /turf/wall(locate(4, 3, 1))
    new /turf/wall(locate(4, 4, 1))
/mob/Login()
    ..()
    loc = locate(3, 2, 1)
"#).unwrap();
    let (ctx, tree, _) = load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let (events, recv) = channel();
    let addr = (0..5).find_map(|_| {
        let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1))).ok().map(|_| addr)
    }).unwrap();
    let timeout = Duration::from_secs(4);
    let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    let (mut ws, _) = tungstenite::client(
        format!("ws://{addr}/?key=Walker&view=delta&sight=shade&appearances=cache&order=runs"), stream,
    ).unwrap();
    let NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else { panic!("expected login") };
    let client = vm.connect(&login, out);
    let mob = vm.client_mob(client).unwrap();
    let mut read_view = || loop {
        let line = ws.read().unwrap().into_text().unwrap();
        let msg: serde_json::Value = serde_json::from_str(&line).unwrap();
        if msg["t"] == "view" || msg["t"] == "view_delta" { break msg; }
    };

    vm.send_views();
    let _v0 = read_view();

    // Move north from (3, 2) to (3, 3): on this step tick, prev_eye = (3, 2)
    // still sees (5, 3) past the corner below (4, 3), so the server must keep
    // (5, 3)'s turf visible during client eyeGlide instead of exposing a black hole.
    let target = vm.grid.get(&(3, 3, 1)).copied().unwrap();
    vm.relocate(mob, Some(target));
    vm.send_views();
    let _v1 = read_view();
    let peek_turf = vm.grid.get(&(5, 3, 1)).copied().unwrap();
    assert!(vm.view_contains(client, peek_turf), "gliding transition tick must retain prev_eye-visible (5,3)");

    // On the next stationary tick at (3, 3), (5, 3) is no longer swept and hides behind (4, 3).
    vm.send_views();
    let _v2 = read_view();
    assert!(!vm.view_contains(client, peek_turf), "stationary tick at (3,3) should hide occluded (5,3)");
}

#[test]
fn client_image_override_float_plane_sends_loc_plane_and_invalidates_on_plane_change() {
    use crate::load;
    use crate::net::{self, NetEvent};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::AtomicU64;
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("plant_override.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
    icon_state = "floor"
/mob
    icon = 'mob.dmi'
    icon_state = "human"
    plane = -4
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
    var/image/I = image('plant.dmi', src, "potted")
    I.override = TRUE
    I.plane = FLOAT_PLANE
    client.images += I
"#).unwrap();
    let (ctx, tree, _) = load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let (events, recv) = channel();
    let addr = (0..5).find_map(|_| {
        let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1))).ok().map(|_| addr)
    }).unwrap();
    let timeout = Duration::from_secs(4);
    let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    let (mut ws, _) = tungstenite::client(
        format!("ws://{addr}/?key=Botanist&view=delta"), stream,
    ).unwrap();
    let NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else { panic!("expected login") };
    let client = vm.connect(&login, out);
    let mob = vm.client_mob(client).unwrap();
    let mut read_view = || loop {
        let line = ws.read().unwrap().into_text().unwrap();
        let msg: serde_json::Value = serde_json::from_str(&line).unwrap();
        if msg["t"] == "view" || msg["t"] == "view_delta" { break msg; }
    };

    vm.send_views();
    let v0 = read_view();
    let atoms0 = v0["atoms"].as_array().unwrap();
    assert!(!atoms0.iter().any(|r| r[0] == mob.0), "override image must hide its loc mob");
    let img0 = atoms0.iter().find(|r| r.get(7).and_then(|v| v.as_u64()) == Some(u64::from(mob.0)))
        .expect("override client.images row must be sent");
    assert_eq!(img0[5]["p"], -32767.0, "image appearance retains FLOAT_PLANE");
    assert_eq!(img0[11], -4.0, "image row must carry loc's effective plane at index 11");

    // Changing the mob's plane (e.g. moving Z-levels) must invalidate and update locPlane.
    vm.set_var(&Value::Ref(mob), "plane", Value::Num(-111.0)).unwrap();
    vm.send_views();
    let v1 = read_view();
    let img1 = v1["atoms"].as_array().unwrap().iter()
        .find(|r| r.get(7).and_then(|v| v.as_u64()) == Some(u64::from(mob.0)))
        .expect("image row must resend when loc plane changes");
    assert_eq!(img1[11], -111.0, "updated image row must carry new loc plane");
}

struct TestThreadsGuard;
impl Drop for TestThreadsGuard {
    fn drop(&mut self) {
        parallel::set_test_view_threads(None);
    }
}

/// Run an identical 12-client multi-protocol scenario under `DMRUN_VIEW_THREADS=1`
/// and `DMRUN_VIEW_THREADS=4`, verifying that every single wire frame emitted for
/// every client across 9 diverse mutation ticks is **byte-for-byte identical**.
fn run_parallel_determinism_scenario(threads: usize) -> Vec<Vec<Vec<String>>> {
    use crate::load;
    use crate::net::{self, NetEvent};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::AtomicU64;
    use std::sync::Arc;

    let _guard = TestThreadsGuard;
    parallel::set_test_view_threads(Some(threads));
    // Reset thread-local LOS cache so both runs start from identical cold state.
    LOS_CACHE.with(|cell| *cell.borrow_mut() = LosCache::default());

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("parallel_det.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 18
    maxy = 18
    maxz = 1
    view = "11x9"
    turf = /turf/floor
    area = /area/station
    mob = /mob/crew
/area/station
    name = "Station"
/turf/floor
    name = "floor"
    icon = 'floor.dmi'
    icon_state = "floor"
    var/atom/movable/lighting_object/lighting_object
/turf/wall
    name = "wall"
    icon = 'wall.dmi'
    icon_state = "wall"
    opacity = 1
    density = 1
/atom/movable/lighting_object
    icon = 'light.dmi'
    icon_state = "lit"
    plane = 15
    layer = 10
/obj/door
    name = "door"
    icon = 'door.dmi'
    icon_state = "closed"
    opacity = 1
/obj/crate
    name = "crate"
    icon = 'crate.dmi'
    icon_state = "crate"
/obj/hud_btn
    name = "btn"
    icon = 'hud.dmi'
    icon_state = "idle"
/obj/plane_master
    appearance_flags = 128
    plane = 15
    render_target = "*lighting"
/mob/crew
    name = "crew"
    icon = 'mob.dmi'
    icon_state = "body"
    glide_size = 8
    plane = -2
/world/var/obj/door/main_door
/world/var/obj/crate/box_a
/world/var/atom/movable/lighting_object/lamp_a
/world/New()
    ..()
    for(var/x in 1 to 18)
        for(var/y in 1 to 18)
            if(x == 1 || y == 1 || x == 18 || y == 18 || (x == 9 && y != 9))
                new /turf/wall(locate(x, y, 1))
            else
                var/turf/floor/T = locate(x, y, 1)
                var/atom/movable/lighting_object/L = new
                T.lighting_object = L
                T.vis_contents += L
                if(x == 6 && y == 6)
                    lamp_a = L
    main_door = new /obj/door(locate(9, 9, 1))
    box_a = new /obj/crate(locate(7, 8, 1))
    box_a.overlays += "stripe"
/mob/crew/Login()
    ..()
    loc = locate(6, 9, 1)
"#).unwrap();

    let (ctx, tree, _) = load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let (events, recv) = channel();
    let addr = (0..5).find_map(|_| {
        let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1))).ok().map(|_| addr)
    }).unwrap();
    let timeout = Duration::from_secs(4);

    // 12 clients covering every wire protocol mode and combination.
    let specs: &[(&str, &str, (i32, i32), bool, bool, i32)] = &[
        ("P00", "", (6, 9), true, true, 0),
        ("P01", "view=delta", (7, 9), true, true, 0),
        ("P02", "view=delta&appearances=cache&order=runs&layers=cache", (6, 8), true, true, 0),
        ("P03", "view=delta&appearances=cache&order=runs&layers=cache&poses=1&sight=shade&edge=guard", (7, 8), true, true, 0),
        ("P04", "view=delta&appearances=cache&order=runs&layers=cache&poses=1&sight=shade&edge=guard", (8, 9), true, false, 0),
        ("P05", "view=delta&appearances=cache&order=runs", (11, 9), true, false, 0),
        ("P06", "view=delta&appearances=cache&layers=cache&sight=shade&edge=guard", (12, 9), false, true, 0),
        ("P07", "view=delta&appearances=cache&order=runs&layers=cache", (11, 10), true, false, SEE_MOBS),
        ("P08", "view=delta&appearances=cache&order=runs&layers=cache&sight=shade", (6, 10), false, false, SEE_THRU),
        ("P09", "view=delta&appearances=cache&order=runs&layers=cache", (6, 10), false, false, BLIND),
        // Two identical public-window clients (no HUD, no images, non-compact) to exercise Transition replay too.
        ("P10", "view=delta", (12, 12), false, false, 0),
        ("P11", "view=delta", (12, 12), false, false, 0),
    ];

    let mut clients = Vec::with_capacity(specs.len());
    let mut mobs = Vec::with_capacity(specs.len());
    let mut sockets = Vec::with_capacity(specs.len());
    let mut hud_btns: Vec<Option<ObjId>> = Vec::with_capacity(specs.len());
    let mut priv_imgs: Vec<Option<ObjId>> = Vec::with_capacity(specs.len());

    let hud_ty = vm.find_type("/obj/hud_btn").unwrap();
    let pm_ty = vm.find_type("/obj/plane_master").unwrap();
    let img_ty = vm.find_type("/image").unwrap();
    let box_a = vm.obj(vm.world).unwrap().vars.get(&vm.syms, "box_a").and_then(Value::as_ref).unwrap();
    let main_door = vm.obj(vm.world).unwrap().vars.get(&vm.syms, "main_door").and_then(Value::as_ref).unwrap();
    let lamp_a = vm.obj(vm.world).unwrap().vars.get(&vm.syms, "lamp_a").and_then(Value::as_ref).unwrap();

    for &(key, query, (px, py), with_hud, with_img, sight_flags) in specs {
        let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        let url = if query.is_empty() {
            format!("ws://{addr}/?key={key}")
        } else {
            format!("ws://{addr}/?key={key}&{query}")
        };
        let (ws, _) = tungstenite::client(url, stream).unwrap();
        ws.get_ref().set_read_timeout(Some(Duration::from_millis(12))).unwrap();
        let NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else { panic!("expected login") };
        let client = vm.connect(&login, out);
        let mob = vm.client_mob(client).unwrap();
        let turf = vm.grid.get(&(px, py, 1)).copied().unwrap();
        vm.relocate(mob, Some(turf));
        if sight_flags != 0 {
            vm.set_var(&Value::Ref(mob), "sight", Value::Num(sight_flags as f32)).unwrap();
        }
        let mut my_btn = None;
        if with_hud {
            let btn = vm.instantiate(hud_ty).unwrap();
            vm.set_var(&Value::Ref(btn), "screen_loc", Value::str("1,1")).unwrap();
            let pm = vm.instantiate(pm_ty).unwrap();
            let screen = vm.get_var(&Value::Ref(client), "screen").unwrap();
            if let Value::List(list) = screen {
                let mut l = list.borrow_mut();
                l.items.push(Value::Ref(btn));
                l.items.push(Value::Ref(pm));
            }
            my_btn = Some(btn);
        }
        let mut my_img = None;
        if with_img {
            let img = vm.instantiate(img_ty).unwrap();
            vm.set_var(&Value::Ref(img), "icon", Value::cached_resource("hud.dmi")).unwrap();
            vm.set_var(&Value::Ref(img), "icon_state", Value::str("mark")).unwrap();
            vm.set_var(&Value::Ref(img), "loc", Value::Ref(box_a)).unwrap();
            vm.set_var(&Value::Ref(img), "plane", Value::Num(-32767.0)).unwrap();
            if key == "P03" {
                vm.set_var(&Value::Ref(img), "override", Value::Num(1.0)).unwrap();
            }
            let imgs = vm.get_var(&Value::Ref(client), "images").unwrap();
            if let Value::List(list) = imgs {
                list.borrow_mut().items.push(Value::Ref(img));
            }
            my_img = Some(img);
        }
        clients.push(client);
        mobs.push(mob);
        sockets.push(ws);
        hud_btns.push(my_btn);
        priv_imgs.push(my_img);
    }

    let drain_all = |sockets: &mut [tungstenite::WebSocket<TcpStream>]| -> Vec<Vec<String>> {
        // Send a tiny flush/drain pass by reading all queued text messages until timeout.
        sockets.iter_mut().map(|ws| {
            let mut msgs = Vec::new();
            loop {
                match ws.read() {
                    Ok(tungstenite::Message::Text(txt)) => {
                        let s = txt.to_string();
                        if s.contains("\"t\":\"view\"") || s.contains("\"t\":\"view_delta\"") {
                            msgs.push(s);
                        }
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            msgs
        }).collect()
    };

    // Drain any login messages first.
    let _ = drain_all(&mut sockets);

    let mut per_tick: Vec<Vec<Vec<String>>> = Vec::new();
    let step = |vm: &mut Vm, sockets: &mut [tungstenite::WebSocket<TcpStream>], out: &mut Vec<Vec<Vec<String>>>| {
        vm.tick_count += 1;
        vm.send_views();
        out.push(drain_all(sockets));
    };

    // Tick 0: initial full views for all 12 clients.
    step(&mut vm, &mut sockets, &mut per_tick);
    // Tick 1: completely stationary (unchanged fast-skip; every client emits 0 frames!).
    step(&mut vm, &mut sockets, &mut per_tick);
    assert!(per_tick[1].iter().all(|v| v.is_empty()), "stationary tick must skip all 12 clients");

    // Tick 2: move several mobs + sub-tile step (triggers pose deltas, edge_guard, ray prev_eye).
    vm.relocate(mobs[2], vm.grid.get(&(7, 8, 1)).copied());
    vm.relocate(mobs[3], vm.grid.get(&(8, 8, 1)).copied());
    vm.set_var(&Value::Ref(mobs[3]), "step_x", Value::Num(8.0)).unwrap();
    vm.relocate(mobs[4], vm.grid.get(&(8, 10, 1)).copied());
    vm.relocate(mobs[5], vm.grid.get(&(10, 9, 1)).copied());
    step(&mut vm, &mut sockets, &mut per_tick);

    // Tick 3: toggle door opacity open -> triggers opacity_rev, ray/visual LOS & departing_ground.
    vm.set_var(&Value::Ref(main_door), "opacity", Value::Num(0.0)).unwrap();
    vm.set_var(&Value::Ref(main_door), "icon_state", Value::str("open")).unwrap();
    step(&mut vm, &mut sockets, &mut per_tick);

    // Tick 4: mutate lighting_object + crate overlays (tests Tile flat_children & flat_lists invalidation).
    vm.set_var(&Value::Ref(lamp_a), "alpha", Value::Num(128.0)).unwrap();
    if let Ok(Value::List(ov)) = vm.get_var(&Value::Ref(box_a), "overlays") {
        ov.borrow_mut().items.push(Value::str("scratched"));
    }
    step(&mut vm, &mut sockets, &mut per_tick);

    // Tick 5: mutate HUD button & private image override/loc (tests screen_fast invalidation).
    if let Some(btn) = hud_btns[3] {
        vm.set_var(&Value::Ref(btn), "icon_state", Value::str("active")).unwrap();
    }
    if let Some(img) = priv_imgs[3] {
        vm.set_var(&Value::Ref(img), "override", Value::Num(0.0)).unwrap();
    }
    vm.set_var(&Value::Ref(mobs[3]), "step_x", Value::Num(0.0)).unwrap();
    step(&mut vm, &mut sockets, &mut per_tick);

    // Tick 6: remove HUD button from client 2 & toggle door closed again.
    if let Ok(Value::List(scr)) = vm.get_var(&Value::Ref(clients[2]), "screen") {
        scr.borrow_mut().items.remove(0);
    }
    vm.set_var(&Value::Ref(main_door), "opacity", Value::Num(1.0)).unwrap();
    vm.set_var(&Value::Ref(main_door), "icon_state", Value::str("closed")).unwrap();
    step(&mut vm, &mut sockets, &mut per_tick);

    // Tick 7: trigger full resync on client 4 while others continue delta streaming.
    vm.clients.get_mut(&clients[4]).unwrap().last_snapshot = None;
    step(&mut vm, &mut sockets, &mut per_tick);

    // Tick 8: steady state again (0 frames for all 12 clients).
    step(&mut vm, &mut sockets, &mut per_tick);
    assert!(per_tick[8].iter().all(|v| v.is_empty()), "final steady-state tick must emit 0 frames");

    per_tick
}

#[test]
fn interleaved_types_and_bucket_collisions_keep_each_objects_wire() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("interleaved.dme");
    let mut source = String::from(r#"
/world
    maxx = 9
    maxy = 9
    maxz = 1
    view = 4
/turf
    icon = 'floor.dmi'
/obj/panel
    icon = 'panel.dmi'
/mob/Login()
    ..()
    loc = locate(5, 5, 1)
"#);
    // More types than cache buckets ensures that a hash match alone
    // cannot certify these rows. The oracle draws every object directly.
    for n in 0..40 {
        writeln!(source, "/obj/panel/t{n}\n    name = \"P{n}\"\n    icon_state = \"S{n}\"").unwrap();
    }
    source.push_str("/world/New()\n    ..()\n    for(var/turf/T in world)\n        new /obj/panel/t0(T)\n        new /obj/panel/t1(T)\n");
    for n in 0..40 {
        writeln!(source, "    new /obj/panel/t{n}(locate(5,5,1))").unwrap();
    }
    std::fs::write(&dme, source).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let mut peers = vec![join(&mut vm, "First", false), join(&mut vm, "Second", true)];
    rows::EXAMPLE_HITS.set(0);
    check(&mut vm, &mut peers);
    assert!(rows::EXAMPLE_HITS.get() > 160, "interleaved panels should reuse both types");
    let tile = vm.grid.get(&(3, 5, 1)).copied().unwrap();
    let owner = vm.obj(tile).unwrap().contents.iter().next().unwrap();
    vm.set_var(&Value::Ref(owner), "pixel_x", Value::Num(-4.0)).unwrap();
    vm.set_var(&Value::Ref(owner), "alpha", Value::Num(120.0)).unwrap();
    check(&mut vm, &mut peers);
    vm.set_var(&Value::Ref(owner), "overlays", Value::list(vec![Value::str("selected")])).unwrap();
    check(&mut vm, &mut peers);
    check(&mut vm, &mut peers);
}

#[test]
fn repeated_map_first_frames_keep_per_object_appearance_and_witnesses() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("first.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 80
    maxy = 20
    maxz = 1
    view = 4
/turf
    icon = 'floor.dmi'
/obj/lamp
    icon = 'lamp.dmi'
    var/v = 0
var/arrivals = 0
/world/New()
    ..()
    for(var/turf/T in world)
        var/obj/lamp/L = new(T)
        L.v = 7
/mob/Login()
    ..()
    var/n = arrivals++
    loc = locate(5 + (n % 8) * 10, 5 + round(n / 8) * 10, 1)
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let mut peers = (0..16).map(|i| join(&mut vm, &format!("P{i}"), i % 2 == 0)).collect::<Vec<_>>();
    let mut samples = [Vec::new(), Vec::new()];
    let mut baseline = None;
    // Alternate order on the same world. Clear the renderer's cross-pass
    // caches and reset each peer to request a real full frame. Never make
    // correctness conditional on timing in shared CI.
    for round in 0..9 {
        for optimized in [round % 2 == 1, round % 2 == 0] {
            rows::EXAMPLE_REUSE.set(optimized);
            rows::EXAMPLE_HITS.set(0);
            vm.caches.view_pass = None;
            for peer in &peers {
                vm.clients.get_mut(&peer.id).unwrap().last_snapshot = None;
            }
            let start = Instant::now();
            vm.send_views();
            samples[usize::from(optimized)].push(start.elapsed().as_micros());
            let wires = peers.iter().map(|peer| {
                peer.rx.try_iter().find(|s| s.starts_with("{\"t\":\"view\"")).unwrap()
            }).collect::<Vec<_>>();
            if let Some(reference) = baseline.as_ref() {
                assert!(reference == &wires, "first-frame bytes changed");
            } else {
                baseline = Some(wires);
            }
            if optimized {
                assert!(rows::EXAMPLE_HITS.get() > 1000, "expected repeated map appearances");
            }
        }
    }
    rows::EXAMPLE_REUSE.set(true);
    for sample in &mut samples { sample.sort_unstable(); }
    eprintln!("first-frame us disabled={:?} enabled={:?}", samples[0], samples[1]);
    for peer in &mut peers {
        peer.previous = Some(frame(&mut vm, peer.id));
    }
    let turf = *vm.grid.get(&(4, 5, 1)).unwrap();
    let lamp = vm.obj(turf).unwrap().contents.iter().find(|&id| vm.obj(id).unwrap().kind == Kind::Obj).unwrap();
    vm.set_var(&Value::Ref(lamp), "alpha", Value::Num(127.0)).unwrap();
    vm.set_var(&Value::Ref(turf), "icon_state", Value::str("worn")).unwrap();
    check(&mut vm, &mut peers);
    vm.set_var(&Value::Ref(lamp), "overlays", Value::list(vec![Value::str("highlight")])).unwrap();
    check(&mut vm, &mut peers);
}

#[test]
fn simple_world_appearance_reuse_preserves_independent_wires() {
    for threads in [1, 4] {
        rows::EXAMPLE_REUSE.set(false);
        let baseline = run_parallel_determinism_scenario(threads);
        rows::EXAMPLE_REUSE.set(true);
        rows::EXAMPLE_HITS.set(0);
        let optimized = run_parallel_determinism_scenario(threads);
        assert!(rows::EXAMPLE_HITS.get() > 0, "exercise shared fragments on actual map rows");
        assert_eq!(baseline, optimized, "wire mismatch with {threads} view workers");
    }
}

#[test]
fn parallel_view_matches_single_thread_byte_for_byte() {
    let single = run_parallel_determinism_scenario(1);
    let parallel = run_parallel_determinism_scenario(4);
    assert_eq!(single.len(), parallel.len());
    for (tick, (s_tick, p_tick)) in single.iter().zip(parallel.iter()).enumerate() {
        assert_eq!(s_tick.len(), p_tick.len(), "client count mismatch at tick {tick}");
        for (client_idx, (s_msgs, p_msgs)) in s_tick.iter().zip(p_tick.iter()).enumerate() {
            assert_eq!(
                s_msgs, p_msgs,
                "byte-for-byte wire mismatch between 1 thread and 4 threads at tick={tick} client=P{client_idx:02}"
            );
        }
    }
    // Sanity check that real frames (including deltas, poses, sightShade, edgeForget, compact dicts) were actually sent.
    assert!(single[0].iter().all(|m| m.len() == 1), "tick 0 must send full view to every client");
    assert!(single[2].iter().any(|m| !m.is_empty()), "tick 2 moves must produce delta frames");
    assert!(single[3].iter().any(|m| !m.is_empty()), "tick 3 door toggle must produce frames");
    assert!(single[4].iter().any(|m| !m.is_empty()), "tick 4 lighting+overlay edit must invalidate flat tile cache");
    assert!(single[5].iter().any(|m| !m.is_empty()), "tick 5 HUD+image edit must invalidate screen_fast");
    assert!(single[7][4].len() == 1, "tick 7 resync must send fresh full frame to P04");
}

#[test]
fn distant_opacity_change_revalidates_unaffected_viewer_los_via_clear_memcmp() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("los_reval.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 30
    maxy = 30
    maxz = 1
/turf/floor
    icon = 'floor.dmi'
/obj/door
    icon = 'door.dmi'
    opacity = 0
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let door_ty = vm.find_type("/obj/door").unwrap();
    let far_door = vm.instantiate(door_ty).unwrap();
    vm.relocate(far_door, vm.grid.get(&(28, 28, 1)).copied());
    let near_door = vm.instantiate(door_ty).unwrap();
    vm.relocate(near_door, vm.grid.get(&(6, 5, 1)).copied());

    let m0 = vm.visual_line_of_sight_seen(5, 5, 1, 3, 3);
    // Toggle distant door at (28, 28) outside (5,5)±3 viewport: opacity_rev bumps,
    // but clear memcmp matches so `visual_line_of_sight_seen` returns the exact same Rc!
    vm.set_var(&Value::Ref(far_door), "opacity", Value::Num(1.0)).unwrap();
    let m1 = vm.visual_line_of_sight_seen(5, 5, 1, 3, 3);
    assert!(Rc::ptr_eq(&m0, &m1), "unaffected viewport must reuse Rc<[bool]> across distant opacity_rev bump");

    // Toggle near door at (6, 5) inside (5,5)±3 viewport: must recompute and occlude (7, 5).
    vm.set_var(&Value::Ref(near_door), "opacity", Value::Num(1.0)).unwrap();
    let m2 = vm.visual_line_of_sight_seen(5, 5, 1, 3, 3);
    assert!(!Rc::ptr_eq(&m0, &m2), "in-viewport opacity change must recompute LOS mask");
    let width = 2 * 3 + 1;
    assert!(!m2[(3 * width + 5) as usize], "(7, 5) behind opaque (6, 5) must now be occluded");
}

#[test]
fn chunk_fanout_matches_legacy_strip_byte_for_byte_single_and_parallel() {
    struct ChunkGuard;
    impl Drop for ChunkGuard {
        fn drop(&mut self) {
            chunk_fanout::set_test_chunk_fanout(None);
        }
    }
    let _guard = ChunkGuard;

    chunk_fanout::set_test_chunk_fanout(Some(false));
    let legacy_1t = run_parallel_determinism_scenario(1);

    chunk_fanout::set_test_chunk_fanout(Some(true));
    let chunked_1t = run_parallel_determinism_scenario(1);
    let chunked_4t = run_parallel_determinism_scenario(4);

    assert_eq!(legacy_1t.len(), chunked_1t.len());
    assert_eq!(legacy_1t.len(), chunked_4t.len());
    for tick in 0..legacy_1t.len() {
        for client_idx in 0..legacy_1t[tick].len() {
            assert_eq!(
                legacy_1t[tick][client_idx], chunked_1t[tick][client_idx],
                "byte-for-byte mismatch between legacy 4-tile strips and 16x16 chunk fan-out at tick={tick} client=P{client_idx:02}"
            );
            assert_eq!(
                legacy_1t[tick][client_idx], chunked_4t[tick][client_idx],
                "byte-for-byte mismatch between legacy 1T and 16x16 chunk fan-out 4T at tick={tick} client=P{client_idx:02}"
            );
        }
    }
}

#[test]
fn chunk_fanout_reuses_arc_payload_and_surgical_tiles_across_crowded_hall() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("hall_chunks.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 24
    maxy = 24
    maxz = 1
    view = "11x9"
    turf = /turf/floor
    mob = /mob/crew
/turf/floor
    name = "floor"
    icon = 'floor.dmi'
    icon_state = "tile"
/obj/lamp
    name = "lamp"
    icon = 'lamp.dmi'
    icon_state = "on"
/mob/crew
    name = "crew"
    icon = 'mob.dmi'
    icon_state = "stand"
/world/New()
    ..()
    new /obj/lamp(locate(10, 10, 1))
/mob/crew/Login()
    ..()
    loc = locate(10, 10, 1)
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let mut mobs = Vec::new();
    let mut rxs = Vec::new();
    for i in 0..24 {
        let (tx, rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: format!("Hall{i:02}"),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: true,
        };
        let c = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let m = vm.client_mob(c).unwrap();
        let px = 8 + (i % 5);
        let py = 8 + (i / 5);
        vm.relocate(m, vm.grid.get(&(px, py, 1)).copied());
        mobs.push(m);
        rxs.push(rx);
    }

    // Tick 0: initial crowded hall pass populates 16×16 chunks ONCE and hits across remaining 23 players.
    vm.send_views();
    let stats0 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert!(stats0.in_pass_hits >= 20, "expected heavy in-pass Rc<ChunkPayload> hits, got {stats0:?}");
    assert!(stats0.rebuilds <= 12, "expected few chunk builds for 24 crowded viewers, got {stats0:?}");

    // Tick 1: completely stationary -> cross-pass flat chunk witness validates without rebuilding!
    vm.send_views();
    let stats1 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert!(
        stats1.cross_pass_revalidations > stats0.cross_pass_revalidations,
        "stationary tick must revalidate chunks via flat witness: before={stats0:?} after={stats1:?}"
    );
    assert_eq!(stats1.rebuilds, stats0.rebuilds, "stationary tick must perform 0 chunk rebuilds");

    // Tick 2: move 1 mob by 1 tile -> surgical reuse preserves unchanged tiles inside the dirty chunk!
    vm.relocate(mobs[0], vm.grid.get(&(13, 10, 1)).copied());
    vm.send_views();
    let stats2 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert!(stats2.rebuilds > stats1.rebuilds, "moving mob must rebuild only its dirty chunk");
    assert!(
        stats2.surgical_tile_reuses > stats1.surgical_tile_reuses,
        "dirty chunk rebuild must surgically reuse untouched tiles: {stats2:?}"
    );

    // Verify lazy pre-encoded binary chunk cache works on cached chunks.
    let pass = vm.caches.view_pass.as_ref().unwrap();
    assert!(pass.chunks.len() > 0);
    drop(rxs);
}

#[test]
#[ignore = "release performance benchmark harness for Track S2 (run with --release -- --ignored --nocapture)"]
fn bench_s2_soa_chunked_binary() {
    use dmrun_protocol::binary_view::{
        decode_view_frame, BinaryViewStreamDecoder, EncodeOptions, OrderUpdate,
    };
    use std::hint::black_box;
    use std::time::Instant;

    println!("\n================ TRACK S2 BENCHMARK SUITE ================");

    // -----------------------------------------------------------------------
    // 1. Turf SoA `sample_rect` + SIMD LOS benchmark (128x128 station, 19x15 viewport)
    // -----------------------------------------------------------------------
    {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("soa_bench.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 128
    maxy = 128
    maxz = 1
    turf = /turf/floor
/turf/floor
    opacity = 0
    density = 0
/turf/wall
    opacity = 1
    density = 1
/obj/door
    opacity = 1
    density = 1
/obj/decal
    opacity = 0
    density = 0
/world/New()
    ..()
    for(var/x in 1 to 128)
        for(var/y in 1 to 128)
            if(((x * 7 + y * 13) % 11 == 0) && x != 64 && y != 64)
                new /turf/wall(locate(x, y, 1))
            else if((x + y) % 5 == 0)
                new /obj/decal(locate(x, y, 1))
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let (cx, cy, cz, rx, ry) = (64, 64, 1, 9, 7);
        let iters = 5_000usize;
        let mut clear = Vec::with_capacity(285);

        // Baseline: pointer-chasing `opaque_turf` per tile.
        let t0 = Instant::now();
        for _ in 0..iters {
            clear.clear();
            for y in cy - ry..=cy + ry {
                let row = vm.grid.row_slice(y, cz);
                for x in cx - rx..=cx + rx {
                    let blocked = vm.grid.get_in_row(row, x, y, cz).is_some_and(|id| vm.opaque_turf(id));
                    clear.push(u8::from(!blocked));
                }
            }
            black_box(&clear);
        }
        let scalar_us = t0.elapsed().as_secs_f64() * 1e6 / iters as f64;

        // Sync SoA once, then measure SIMD contiguous `sample_clear_rect_soa`.
        let t_sync = Instant::now();
        vm.sync_turf_grid_opacity_rect(cz, cx - rx, cx + rx, cy - ry, cy + ry);
        let sync_once_us = t_sync.elapsed().as_secs_f64() * 1e6;

        let rev = vm.opacity_rev;
        let mut clear_soa = Vec::with_capacity(285);
        let t1 = Instant::now();
        for _ in 0..iters {
            clear_soa.clear();
            let ok = vm.grid.sample_clear_rect_soa(cz, cx - rx, cx + rx, cy - ry, cy + ry, rev, &mut clear_soa);
            debug_assert!(ok);
            black_box(&clear_soa);
        }
        let soa_us = t1.elapsed().as_secs_f64() * 1e6 / iters as f64;
        assert_eq!(clear, clear_soa, "SoA sample_rect must match scalar bit-for-bit");

        // Compare `visual_visibility` (legacy brute-force vs optimized fast path) on rooms & open hall.
        let vis_ref = |cl: &[u8]| -> Vec<bool> {
            let width = 2 * rx + 1;
            let height = 2 * ry + 1;
            let len = (width * height) as usize;
            let center = ry * width + rx;
            let mut visible = Vec::with_capacity(len);
            for y in -ry..=ry {
                let step_y = y.signum() * width;
                let dy = y.abs();
                let dy2 = 2 * dy;
                let row_target = center + y * width;
                for x in -rx..=rx {
                    let target = row_target + x;
                    let step_x = x.signum();
                    let dx = x.abs();
                    let dx2 = 2 * dx;
                    let (mut next_x, mut next_y) = (dy, dx);
                    let mut cell = center;
                    let seen = loop {
                        if cell == target { break true; }
                        if next_x < next_y { cell += step_x; next_x += dy2; }
                        else if next_x > next_y { cell += step_y; next_y += dx2; }
                        else {
                            if cl[(cell + step_x) as usize] == 0 && cl[(cell + step_y) as usize] == 0 { break false; }
                            cell += step_x + step_y; next_x += dy2; next_y += dx2;
                        }
                        if cell != target && cl[cell as usize] == 0 { break false; }
                    };
                    visible.push(seen);
                }
            }
            visible
        };

        let open_clear = vec![1u8; 285];
        let los_iters = 5_000usize;
        let t_vr_room = Instant::now();
        for _ in 0..los_iters { black_box(vis_ref(&clear_soa)); }
        let vr_room_us = t_vr_room.elapsed().as_secs_f64() * 1e6 / los_iters as f64;

        let t_vf_room = Instant::now();
        for _ in 0..los_iters { black_box(crate::world::stock_visibility::visual_visibility(&clear_soa, rx, ry)); }
        let vf_room_us = t_vf_room.elapsed().as_secs_f64() * 1e6 / los_iters as f64;

        let t_vr_open = Instant::now();
        for _ in 0..los_iters { black_box(vis_ref(&open_clear)); }
        let vr_open_us = t_vr_open.elapsed().as_secs_f64() * 1e6 / los_iters as f64;

        let t_vf_open = Instant::now();
        for _ in 0..los_iters { black_box(crate::world::stock_visibility::visual_visibility(&open_clear, rx, ry)); }
        let vf_open_us = t_vf_open.elapsed().as_secs_f64() * 1e6 / los_iters as f64;

        // End-to-end sample_rect + visual_visibility (before vs after).
        let e2e_before = scalar_us + vr_room_us;
        let e2e_after = soa_us + vf_room_us;

        println!("[1. Turf SoA + SIMD Spatial/LOS (19x15 = 285 tiles on 128x128 map)]");
        println!("  sample_rect scalar (pointer-chasing) : {scalar_us:7.3} us");
        println!("  sample_rect SoA+SSE2 (synced)        : {soa_us:7.3} us  ({:.2}x faster, 1-time chunk sync = {sync_once_us:.2} us)", scalar_us / soa_us);
        println!("  visual_visibility room  (ref -> opt) : {vr_room_us:7.3} us -> {vf_room_us:7.3} us ({:.2}x)", vr_room_us / vf_room_us);
        println!("  visual_visibility open  (ref -> opt) : {vr_open_us:7.3} us -> {vf_open_us:7.3} us ({:.2}x)", vr_open_us / vf_open_us);
        println!("  E2E sample+LOS room     (ref -> opt) : {e2e_before:7.3} us -> {e2e_after:7.3} us ({:.2}x)", e2e_before / e2e_after);
    }

    // -----------------------------------------------------------------------
    // 2. Crowded-Hall 16x16 Chunked Fan-Out Scaling: 50 / 100 / 200 / 400 players (1T & 4T)
    // -----------------------------------------------------------------------
    println!("\n[2. Crowded-Hall Fan-Out Scaling (19x15 view, 13 HUD items/player, 10% moving/tick)]");
    println!("  Players | Mode       | 1T Active ms | 1T Static ms | 4T Active ms | 4T Static ms | Chunk Hits / Rebuilds / Surgical");
    for &players in &[50usize, 100, 200, 400] {
        for &chunked in &[false, true] {
            let run_mode = |threads: usize| -> (f64, f64, chunk_fanout::ChunkStats) {
                parallel::set_test_view_threads(Some(threads));
                chunk_fanout::set_test_chunk_fanout(Some(chunked));
                LOS_CACHE.with(|cell| *cell.borrow_mut() = LosCache::default());

                let dir = tempfile::tempdir().unwrap();
                let dme = dir.path().join("hall_bench.dme");
                std::fs::write(
                    &dme,
                    r#"
/world
    maxx = 48
    maxy = 48
    maxz = 1
    view = "19x15"
    turf = /turf/floor
    area = /area/hall
    mob = /mob/crew
/area/hall
    name = "Central Hallway"
/turf/floor
    name = "steel floor"
    icon = 'icons/turf/floors.dmi'
    icon_state = "floor"
    var/atom/movable/lighting_object/lighting_object
/turf/wall
    name = "reinforced wall"
    icon = 'icons/turf/walls.dmi'
    icon_state = "rwall"
    opacity = 1
    density = 1
/atom/movable/lighting_object
    icon = 'icons/effects/lighting.dmi'
    icon_state = "light"
    plane = 15
    layer = 10
/obj/crate
    name = "supply crate"
    icon = 'icons/obj/crates.dmi'
    icon_state = "crate"
/obj/hud_btn
    name = "HUD"
    icon = 'icons/mob/screen.dmi'
    icon_state = "btn"
/obj/plane_master
    appearance_flags = 128
    plane = 15
    render_target = "*lighting"
/mob/crew
    name = "Crewmember"
    icon = 'icons/mob/human.dmi'
    icon_state = "body"
    glide_size = 8
    plane = -2
/world/New()
    ..()
    for(var/x in 1 to 48)
        for(var/y in 1 to 48)
            if(x == 1 || y == 1 || x == 48 || y == 48)
                new /turf/wall(locate(x, y, 1))
            else
                var/turf/floor/T = locate(x, y, 1)
                var/atom/movable/lighting_object/L = new
                T.lighting_object = L
                T.vis_contents += L
                if(x >= 16 && x <= 32 && y >= 16 && y <= 32 && ((x + y) % 9 == 0))
                    new /obj/crate(T)
/mob/crew/Login()
    ..()
    loc = locate(24, 24, 1)
"#,
                )
                .unwrap();

                let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
                let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
                vm.boot(&[]).unwrap();

                let hud_ty = vm.find_type("/obj/hud_btn").unwrap();
                let pm_ty = vm.find_type("/obj/plane_master").unwrap();
                let mut mobs = Vec::with_capacity(players);
                let mut rxs = Vec::with_capacity(players);

                for i in 0..players {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let login = crate::net::Login {
                        key: format!("Crew{i:03}"),
                        locale: "en".into(),
                        address: "127.0.0.1".into(),
                        token: String::new(),
                        cid: String::new(),
                        view_delta: true,
                    };
                    let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
                    let mob = vm.client_mob(client).unwrap();
                    // Pack all players in a crowded 16×16 central station hall (17..=32, 17..=32).
                    let px = 17 + (i as i32 % 16);
                    let py = 17 + ((i as i32 / 16) % 16);
                    vm.relocate(mob, vm.grid.get(&(px, py, 1)).copied());
                    if let Ok(Value::List(ov)) = vm.get_var(&Value::Ref(mob), "overlays") {
                        let mut l = ov.borrow_mut();
                        l.items.push(Value::str("jumpsuit"));
                        l.items.push(Value::str("shoes"));
                    }
                    // Realistic 12 HUD buttons + 1 plane master per player.
                    let screen = vm.get_var(&Value::Ref(client), "screen").unwrap();
                    if let Value::List(list) = screen {
                        let mut l = list.borrow_mut();
                        for b in 0..12 {
                            let btn = vm.instantiate(hud_ty).unwrap();
                            vm.set_var(&Value::Ref(btn), "screen_loc", Value::str(&format!("{},1", b + 1))).unwrap();
                            l.items.push(Value::Ref(btn));
                        }
                        let pm = vm.instantiate(pm_ty).unwrap();
                        l.items.push(Value::Ref(pm));
                    }
                    mobs.push(mob);
                    rxs.push(rx);
                }

                // Warmup tick 0 (initial full snapshots).
                vm.send_views();
                for rx in &rxs { while rx.try_recv().is_ok() {} }
                // Warmup tick 1 (settles chunk union masks).
                vm.send_views();
                for rx in &rxs { while rx.try_recv().is_ok() {} }

                // Measure stationary ticks (10 ticks).
                let static_ticks = 10usize;
                let ts = Instant::now();
                for _ in 0..static_ticks {
                    vm.tick_count += 1;
                    vm.send_views();
                }
                let static_ms = ts.elapsed().as_secs_f64() * 1e3 / static_ticks as f64;
                for rx in &rxs { while rx.try_recv().is_ok() {} }

                // Reset chunk stats before active ticks.
                if let Some(vp) = vm.caches.view_pass.as_mut() {
                    vp.chunks.stats = chunk_fanout::ChunkStats::default();
                }

                // Measure active ticks (15 ticks, 10% of players moving 1 tile + rotating each tick).
                let active_ticks = 15usize;
                let movers = (players / 10).max(5);
                let mut total_active = std::time::Duration::ZERO;
                for tick in 0..active_ticks {
                    for m in 0..movers {
                        let idx = (tick * 7 + m * 3) % players;
                        let mob = mobs[idx];
                        let (mx, my, mz) = vm.coords(mob).unwrap();
                        let nx = if tick % 2 == 0 { (mx + 1).min(32) } else { (mx - 1).max(17) };
                        let ny = my;
                        vm.relocate(mob, vm.grid.get(&(nx, ny, mz)).copied());
                        vm.set_var(&Value::Ref(mob), "dir", Value::Num(if tick % 2 == 0 { 4.0 } else { 8.0 })).unwrap();
                    }
                    vm.tick_count += 1;
                    let ta = Instant::now();
                    vm.send_views();
                    total_active += ta.elapsed();
                    for rx in &rxs { while rx.try_recv().is_ok() {} }
                }
                let active_ms = total_active.as_secs_f64() * 1e3 / active_ticks as f64;
                let stats = vm.caches.view_pass.as_ref().map_or_default(|vp| vp.chunks.stats);

                parallel::set_test_view_threads(None);
                chunk_fanout::set_test_chunk_fanout(None);
                (active_ms, static_ms, stats)
            };

            let (a1, s1, st1) = run_mode(1);
            let (a4, s4, _) = run_mode(4);
            let label = if chunked { "Chunk16x16" } else { "Strip4x1  " };
            println!(
                "  {players:7} | {label} | {a1:12.3} | {s1:12.3} | {a4:12.3} | {s4:12.3} | {} / {} / {}",
                st1.in_pass_hits + st1.cross_pass_revalidations,
                st1.rebuilds,
                st1.surgical_tile_reuses
            );
        }
    }

    // -----------------------------------------------------------------------
    // 3. DMRB v1 Binary View Wire Size & Encode/Decode Speed vs JSON view=delta
    // -----------------------------------------------------------------------
    println!("\n[3. DMRB v1 Binary View vs JSON Full & JSON view=delta (19x15 view, ~350 atoms + 13 HUD)]");
    {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("wire_bench.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 32
    maxy = 32
    maxz = 1
    view = "19x15"
    turf = /turf/floor
    mob = /mob/crew
/turf/floor
    name = "steel floor"
    icon = 'icons/turf/floors.dmi'
    icon_state = "floor"
/turf/wall
    name = "reinforced wall"
    icon = 'icons/turf/walls.dmi'
    icon_state = "rwall"
    opacity = 1
/obj/crate
    name = "supply crate"
    icon = 'icons/obj/crates.dmi'
    icon_state = "crate"
/obj/hud_btn
    name = "HUD Button"
    icon = 'icons/mob/screen.dmi'
    icon_state = "btn"
/mob/crew
    name = "Assistant"
    icon = 'icons/mob/human.dmi'
    icon_state = "body"
    glide_size = 8
/world/New()
    ..()
    for(var/x in 1 to 32)
        new /turf/wall(locate(x, 1, 1))
        new /turf/wall(locate(x, 32, 1))
    for(var/i in 1 to 20)
        new /obj/crate(locate(10 + (i % 10), 10 + (i / 10), 1))
/mob/crew/Login()
    ..()
    loc = locate(16, 16, 1)
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let hud_ty = vm.find_type("/obj/hud_btn").unwrap();
        let mob_ty = vm.find_type("/mob/crew").unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "Observer".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: true,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let screen = vm.get_var(&Value::Ref(client), "screen").unwrap();
        if let Value::List(list) = screen {
            let mut l = list.borrow_mut();
            for b in 0..13 {
                let btn = vm.instantiate(hud_ty).unwrap();
                vm.set_var(&Value::Ref(btn), "screen_loc", Value::str(&format!("{},1", b + 1))).unwrap();
                l.items.push(Value::Ref(btn));
            }
        }
        // Populate 50 crew mobs inside the 19×15 viewport.
        let mut npcs = Vec::new();
        for i in 0..50 {
            let m = vm.instantiate(mob_ty).unwrap();
            let px = 11 + (i % 10);
            let py = 12 + (i / 10);
            vm.relocate(m, vm.grid.get(&(px, py, 1)).copied());
            if let Ok(Value::List(ov)) = vm.get_var(&Value::Ref(m), "overlays") {
                let mut l = ov.borrow_mut();
                l.items.push(Value::str("jumpsuit"));
                l.items.push(Value::str("helmet"));
            }
            npcs.push(m);
        }

        vm.send_views();
        let snap0 = vm.clients[&client].last_snapshot.as_ref().unwrap();
        let atoms0 = snap0.atoms.order.clone();
        let screen0 = snap0.screen.order.clone();
        let header0 = snap0.header;
        let eye0 = snap0.eye.unwrap();
        let icon_size = vm.world_icon_size();

        // Active tick: 10 mobs move 1 tile (pose deltas + order runs) + 2 mobs change icon_state.
        for i in 0..10 {
            let m = npcs[i];
            let (mx, my, mz) = vm.coords(m).unwrap();
            vm.relocate(m, vm.grid.get(&(mx + 1, my, mz)).copied());
            vm.set_var(&Value::Ref(m), "dir", Value::Num(4.0)).unwrap();
        }
        for i in 10..12 {
            vm.set_var(&Value::Ref(npcs[i]), "icon_state", Value::str("lying")).unwrap();
        }
        vm.send_views();
        let snap1 = vm.clients[&client].last_snapshot.as_ref().unwrap();
        let atoms1 = snap1.atoms.order.clone();
        let screen1 = snap1.screen.order.clone();
        let header1 = snap1.header;
        let eye1 = snap1.eye.unwrap();

        // Compute delta diff structures once for fair comparison.
        let mut prev_rows = Rows::default();
        let mut tmp_in = atoms0.clone();
        let mut tmp_p = Vec::new();
        let mut tmp_ch = Vec::new();
        prev_rows.update(&mut tmp_in, &mut tmp_p, &mut tmp_ch, None, None);

        let atom_order_bin = binary_wire::build_order_runs(&prev_rows.order, &prev_rows.index, &atoms1);
        let mut atom_runs_json = String::new();
        let mut changed_atoms = Vec::new();
        let mut poses = Vec::new();
        let mut incoming1 = atoms1.clone();
        prev_rows.update(&mut incoming1, &mut tmp_p, &mut changed_atoms, Some(&mut atom_runs_json), Some(&mut poses));

        let dict = dictionary::Dictionary::default();
        let empty_guard = crate::fast::HashSet::default();
        let bench_iters = 500usize;

        // --- Full Frame Comparison ---
        let full_json_raw = rows::message(header0, &atoms0, &screen0, None);
        let mut j_known = dictionary::SlotTable::default();
        let mut j_layers = dictionary::SlotTable::default();
        let t_jf = Instant::now();
        let mut full_json_compact = String::new();
        for _ in 0..bench_iters {
            j_known.reset();
            j_layers.reset();
            full_json_compact = rows::encode(
                header0,
                &atoms0,
                &screen0,
                None,
                Some(rows::CompactView {
                    table: &dict,
                    known: &mut j_known,
                    layers: Some(&mut j_layers),
                    runs: None,
                    poses: None,
                }),
            );
            black_box(&full_json_compact);
        }
        let jf_enc_us = t_jf.elapsed().as_secs_f64() * 1e6 / bench_iters as f64;

        let t_jf_dec = Instant::now();
        for _ in 0..bench_iters {
            let v: serde_json::Value = serde_json::from_str(&full_json_compact).unwrap();
            black_box(v);
        }
        let jf_dec_us = t_jf_dec.elapsed().as_secs_f64() * 1e6 / bench_iters as f64;

        let mut b_state = binary_wire::BinaryClientState::default();
        let t_bf = Instant::now();
        let mut full_bin_raw = Vec::new();
        for _ in 0..bench_iters {
            full_bin_raw = binary_wire::encode_view_binary(
                header0,
                icon_size,
                &atoms0,
                &screen0,
                None,
                OrderUpdate::Unchanged,
                OrderUpdate::Unchanged,
                &[],
                binary_wire::BinaryViewExtras {
                    ext2:None,
                    eye: eye0,
                    time: None,
                    edge_guard: &empty_guard,
                    edge_forget: &[],
                    sight_shade: None,
                    sight_opaque: None,
                    sight_turf_opaque: None,
                    sight_flags: 0,
                    trace_move: None,
                    compact_dict: true,
                },
                &dict,
                &mut b_state,
                EncodeOptions::raw(),
            );
            black_box(&full_bin_raw);
        }
        let bf_enc_us = t_bf.elapsed().as_secs_f64() * 1e6 / bench_iters as f64;

        let t_bf_def = Instant::now();
        let mut full_bin_def = Vec::new();
        for _ in 0..bench_iters {
            full_bin_def = binary_wire::encode_view_binary(
                header0,
                icon_size,
                &atoms0,
                &screen0,
                None,
                OrderUpdate::Unchanged,
                OrderUpdate::Unchanged,
                &[],
                binary_wire::BinaryViewExtras {
                    ext2:None,
                    eye: eye0,
                    time: None,
                    edge_guard: &empty_guard,
                    edge_forget: &[],
                    sight_shade: None,
                    sight_opaque: None,
                    sight_turf_opaque: None,
                    sight_flags: 0,
                    trace_move: None,
                    compact_dict: true,
                },
                &dict,
                &mut b_state,
                EncodeOptions::deflated(),
            );
            black_box(&full_bin_def);
        }
        let bf_def_enc_us = t_bf_def.elapsed().as_secs_f64() * 1e6 / bench_iters as f64;

        let t_bf_dec = Instant::now();
        for _ in 0..bench_iters {
            let f = decode_view_frame(&full_bin_raw).unwrap();
            black_box(f);
        }
        let bf_dec_us = t_bf_dec.elapsed().as_secs_f64() * 1e6 / bench_iters as f64;

        let t_bf_def_dec = Instant::now();
        for _ in 0..bench_iters {
            let f = decode_view_frame(&full_bin_def).unwrap();
            black_box(f);
        }
        let bf_def_dec_us = t_bf_def_dec.elapsed().as_secs_f64() * 1e6 / bench_iters as f64;

        // --- Active Delta Frame Comparison (10 moving poses + 2 app edits + RLE runs) ---
        let mut j_known_base = j_known.clone();
        let mut j_layers_base = j_layers.clone();
        let t_jd = Instant::now();
        let mut delta_json = String::new();
        for _ in 0..bench_iters {
            j_known.clone_from(&j_known_base);
            j_layers.clone_from(&j_layers_base);
            delta_json = rows::encode(
                header1,
                &atoms1,
                &screen1,
                Some((&changed_atoms, &[])),
                Some(rows::CompactView {
                    table: &dict,
                    known: &mut j_known,
                    layers: Some(&mut j_layers),
                    runs: Some((&atom_runs_json, "")),
                    poses: Some(&poses),
                }),
            );
            black_box(&delta_json);
        }
        let jd_enc_us = t_jd.elapsed().as_secs_f64() * 1e6 / bench_iters as f64;

        let t_jd_dec = Instant::now();
        for _ in 0..bench_iters {
            let v: serde_json::Value = serde_json::from_str(&delta_json).unwrap();
            black_box(v);
        }
        let jd_dec_us = t_jd_dec.elapsed().as_secs_f64() * 1e6 / bench_iters as f64;

        let b_known_base = b_state.known_appearances.clone();
        let b_layers_base = b_state.known_layers.clone();
        let t_bd = Instant::now();
        let mut delta_bin_raw = Vec::new();
        for _ in 0..bench_iters {
            b_state.known_appearances.clone_from(&b_known_base);
            b_state.known_layers.clone_from(&b_layers_base);
            delta_bin_raw = binary_wire::encode_view_binary(
                header1,
                icon_size,
                &atoms1,
                &screen1,
                Some((&changed_atoms, &[])),
                atom_order_bin.clone(),
                OrderUpdate::Unchanged,
                &poses,
                binary_wire::BinaryViewExtras {
                    ext2:None,
                    eye: eye1,
                    time: None,
                    edge_guard: &empty_guard,
                    edge_forget: &[],
                    sight_shade: None,
                    sight_opaque: None,
                    sight_turf_opaque: None,
                    sight_flags: 0,
                    trace_move: None,
                    compact_dict: true,
                },
                &dict,
                &mut b_state,
                EncodeOptions::raw(),
            );
            black_box(&delta_bin_raw);
        }
        let bd_enc_us = t_bd.elapsed().as_secs_f64() * 1e6 / bench_iters as f64;

        let delta_bin_def = {
            b_state.known_appearances.clone_from(&b_known_base);
            b_state.known_layers.clone_from(&b_layers_base);
            binary_wire::encode_view_binary(
                header1,
                icon_size,
                &atoms1,
                &screen1,
                Some((&changed_atoms, &[])),
                atom_order_bin.clone(),
                OrderUpdate::Unchanged,
                &poses,
                binary_wire::BinaryViewExtras {
                    ext2:None,
                    eye: eye1,
                    time: None,
                    edge_guard: &empty_guard,
                    edge_forget: &[],
                    sight_shade: None,
                    sight_opaque: None,
                    sight_turf_opaque: None,
                    sight_flags: 0,
                    trace_move: None,
                    compact_dict: true,
                },
                &dict,
                &mut b_state,
                EncodeOptions::deflated(),
            )
        };

        let t_bd_dec = Instant::now();
        for _ in 0..bench_iters {
            let f = decode_view_frame(&delta_bin_raw).unwrap();
            black_box(f);
        }
        let bd_dec_us = t_bd_dec.elapsed().as_secs_f64() * 1e6 / bench_iters as f64;

        // Verify stream apply succeeds cleanly!
        let mut sdec = BinaryViewStreamDecoder::default();
        let r0 = sdec.decode_and_apply(&full_bin_def).unwrap();
        let r1 = sdec.decode_and_apply(&delta_bin_raw).unwrap();
        assert_eq!(r0.atoms.len(), atoms0.len());
        assert_eq!(r1.atoms.len(), atoms1.len());

        assert_eq!([full_bin_raw.len(),full_bin_def.len(),delta_bin_raw.len(),delta_bin_def.len()],[3496,1618,290,246],"legacy DMRB v1 without EXT2");
        let _ = (&mut j_known_base, &mut j_layers_base);
        println!("  Full Snapshot ({} atoms + {} HUD):", atoms0.len(), screen0.len());
        println!("    JSON full (uncompacted)  : {:6} B", full_json_raw.len());
        println!("    JSON compact (ac=1)      : {:6} B | enc {jf_enc_us:6.2} us | dec {jf_dec_us:6.2} us", full_json_compact.len());
        println!("    DMRB v1 raw              : {:6} B ({:.2}x smaller vs compact, {:.2}x vs raw) | enc {bf_enc_us:6.2} us | dec {bf_dec_us:6.2} us",
            full_bin_raw.len(), full_json_compact.len() as f64 / full_bin_raw.len() as f64, full_json_raw.len() as f64 / full_bin_raw.len() as f64);
        println!("    DMRB v1 deflate          : {:6} B ({:.2}x smaller vs compact, {:.2}x vs raw) | enc {bf_def_enc_us:6.2} us | dec {bf_def_dec_us:6.2} us",
            full_bin_def.len(), full_json_compact.len() as f64 / full_bin_def.len() as f64, full_json_raw.len() as f64 / full_bin_def.len() as f64);
        println!("  Active Delta ({} changed rows, {} pose deltas, RLE runs):", changed_atoms.len(), poses.len());
        println!("    JSON view=delta compact  : {:6} B | enc {jd_enc_us:6.2} us | dec {jd_dec_us:6.2} us", delta_json.len());
        println!("    DMRB v1 raw              : {:6} B ({:.2}x smaller) | enc {bd_enc_us:6.2} us | dec {bd_dec_us:6.2} us",
            delta_bin_raw.len(), delta_json.len() as f64 / delta_bin_raw.len() as f64);
        println!("    DMRB v1 deflate          : {:6} B ({:.2}x smaller)",
            delta_bin_def.len(), delta_json.len() as f64 / delta_bin_def.len() as f64);
    }
    println!("==========================================================\n");
}

#[test]
fn ws_view_bin_emits_canonical_dmrb_v1_full_and_delta_across_raw_deflate_and_parallel() {
    use crate::net::{self, NetEvent};
    use dmrun_protocol::binary_view::{
        app_to_json, decode_view_frame, peek_header, BinaryViewStreamDecoder, FLAG_COMPRESSED_DEFLATE,
        FLAG_DELTA, FLAG_FULL, HEADER_LEN,
    };
    use flate2::{Decompress, FlushDecompress};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{atomic::AtomicU64, Arc};
    use std::time::Duration;
    use tungstenite::Message;

    fn inflate_ws_frame(inflate: &mut Decompress, frame: &[u8]) -> Vec<u8> {
        assert!(frame.len() >= 4, "deflate WS frame too short");
        let expected = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
        let mut out = Vec::with_capacity(expected);
        let mut consumed = 0usize;
        let payload = &frame[4..];
        while out.len() < expected {
            let before_in = inflate.total_in();
            let before_out = inflate.total_out();
            let old_len = out.len();
            out.resize(expected, 0);
            inflate
                .decompress(&payload[consumed..], &mut out[old_len..], FlushDecompress::Sync)
                .unwrap();
            let din = (inflate.total_in() - before_in) as usize;
            let dout = (inflate.total_out() - before_out) as usize;
            consumed += din;
            out.truncate(old_len + dout);
            assert!(din > 0 || dout > 0, "stalled inflate");
        }
        if consumed < payload.len() {
            let mut scratch = [0u8; 16];
            while consumed < payload.len() {
                let before_in = inflate.total_in();
                let _ = inflate.decompress(&payload[consumed..], &mut scratch, FlushDecompress::Sync);
                let din = (inflate.total_in() - before_in) as usize;
                consumed += din;
                if din == 0 {
                    break;
                }
            }
        }
        out
    }

    for threads in [1usize, 4usize] {
        parallel::set_test_view_threads(Some(threads));
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("ws_bin.dme");
        std::fs::write(
            &dme,
            r##"
/world
    maxx = 12
    maxy = 12
    maxz = 1
    view = 3
    turf = /turf/floor
    mob = /mob/crew
/turf/floor
    name = "floor"
    icon = 'floor.dmi'
    icon_state = "tile"
/turf/wall
    name = "wall"
    icon = 'wall.dmi'
    icon_state = "wall"
    opacity = 1
/obj/crate
    name = "crate"
    icon = 'crate.dmi'
    icon_state = "closed"
    color = "#88aacc"
/obj/hud_btn
    name = "HUD"
    icon = 'hud.dmi'
    icon_state = "idle"
    screen_loc = "1,1"
/mob/crew
    name = "Crew"
    icon = 'mob.dmi'
    icon_state = "stand"
    glide_size = 8
/world/New()
    ..()
    new /turf/wall(locate(8, 6, 1))
    new /obj/crate(locate(7, 6, 1))
/mob/crew/Login()
    ..()
    loc = locate(6, 6, 1)
"##,
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let (events, recv) = channel();
        let addr = (0..5)
            .find_map(|_| {
                let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
                net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                    .ok()
                    .map(|_| addr)
            })
            .expect("loopback listener");
        let timeout = Duration::from_secs(4);

        let open_ws = |query: &str| {
            let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
            stream.set_read_timeout(Some(timeout)).unwrap();
            let (ws, _) = tungstenite::client(format!("ws://{addr}/?{query}"), stream).unwrap();
            let NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else {
                panic!("expected Connect");
            };
            (ws, login, out)
        };

        let (mut ws_bin_raw, login_raw, out_raw) =
            open_ws("key=BinRaw&view=bin&sight=shade&edge=guard&poses=1");
        assert!(login_raw.view_delta);
        assert!(out_raw.view_binary());
        assert!(!out_raw.ws_deflate());
        let c_raw = vm.connect(&login_raw, out_raw);

        let (mut ws_bin_def, login_def, out_def) =
            open_ws("key=BinDef&view=binary&sight=shade&edge=guard&poses=1&compress=deflate");
        assert!(login_def.view_delta);
        assert!(out_def.view_binary());
        assert!(out_def.ws_deflate());
        let c_def = vm.connect(&login_def, out_def);

        let (mut ws_json, login_json, out_json) =
            open_ws("key=JsonRef&view=delta&appearances=cache&order=runs&layers=cache&sight=shade&edge=guard&poses=1");
        assert!(login_json.view_delta);
        assert!(!out_json.view_binary());
        let c_json = vm.connect(&login_json, out_json);

        // Fourth client triggers parallel Phase2Job path when threads == 4.
        let (mut ws_bin_extra, login_extra, out_extra) =
            open_ws("key=BinExtra&view=bin&sight=shade&edge=guard&poses=1");
        let c_extra = vm.connect(&login_extra, out_extra);

        // Give every client an identical HUD object so screen HUD rows are verified too.
        let hud = vm.instantiate(vm.find_type("/obj/hud_btn").unwrap()).unwrap();
        for c in [c_raw, c_def, c_json, c_extra] {
            vm.set_var(&Value::Ref(c), "screen", Value::list(vec![Value::Ref(hud)]))
                .unwrap();
        }

        let mut def_inflater = Decompress::new(false);
        let mut dec_raw = BinaryViewStreamDecoder::default();
        let mut dec_def = BinaryViewStreamDecoder::default();
        let mut dec_extra = BinaryViewStreamDecoder::default();

        let read_dmrb_raw = |ws: &mut tungstenite::WebSocket<TcpStream>| -> Vec<u8> {
            loop {
                match ws.read().unwrap() {
                    Message::Binary(b) => return b,
                    Message::Text(_) => continue,
                    other => panic!("unexpected frame on raw bin ws: {other:?}"),
                }
            }
        };
        let read_dmrb_deflated =
            |ws: &mut tungstenite::WebSocket<TcpStream>, inf: &mut Decompress| -> Vec<u8> {
                loop {
                    match ws.read().unwrap() {
                        Message::Binary(b) => {
                            let bytes = inflate_ws_frame(inf, &b);
                            if bytes.starts_with(b"DMRB") {
                                return bytes;
                            }
                        }
                        other => panic!("unexpected frame on deflate bin ws: {other:?}"),
                    }
                }
            };
        let read_json_view = |ws: &mut tungstenite::WebSocket<TcpStream>| -> serde_json::Value {
            loop {
                let text = ws.read().unwrap().into_text().unwrap();
                let msg: serde_json::Value = serde_json::from_str(&text).unwrap();
                if matches!(msg["t"].as_str(), Some("view" | "view_delta")) {
                    return msg;
                }
            }
        };

        // Step 0: Initial full view.
        vm.send_views();
        let pkt_raw_0 = read_dmrb_raw(&mut ws_bin_raw);
        let pkt_def_0 = read_dmrb_deflated(&mut ws_bin_def, &mut def_inflater);
        let pkt_extra_0 = read_dmrb_raw(&mut ws_bin_extra);
        let json_0 = read_json_view(&mut ws_json);

        assert!(pkt_raw_0.len() >= HEADER_LEN && &pkt_raw_0[..4] == b"DMRB");
        assert!(pkt_def_0.len() >= HEADER_LEN && &pkt_def_0[..4] == b"DMRB");
        let (hdr_raw_0, flags_raw_0) = peek_header(&pkt_raw_0).unwrap();
        let (hdr_def_0, flags_def_0) = peek_header(&pkt_def_0).unwrap();
        assert_eq!(flags_raw_0 & FLAG_FULL, FLAG_FULL);
        assert_eq!(flags_def_0 & FLAG_FULL, FLAG_FULL);
        // Persistent WS deflate stream MUST send raw uncompressed DMRB (zero double-compression).
        assert_eq!(flags_def_0 & FLAG_COMPRESSED_DEFLATE, 0);
        assert_eq!(hdr_raw_0.seq, 1);
        assert_eq!(hdr_def_0.seq, 1);

        let frame_raw_0 = decode_view_frame(&pkt_raw_0).unwrap();
        let frame_def_0 = decode_view_frame(&pkt_def_0).unwrap();
        assert_eq!(frame_raw_0.header, frame_def_0.header);
        assert_eq!(frame_raw_0.atoms.len(), frame_def_0.atoms.len());

        let view_raw_0 = dec_raw.apply(&frame_raw_0).unwrap();
        let view_def_0 = dec_def.apply(&frame_def_0).unwrap();
        let view_extra_0 = dec_extra.decode_and_apply(&pkt_extra_0).unwrap();
        assert_eq!(view_raw_0.atoms, view_def_0.atoms);
        assert_eq!(view_raw_0.atoms, view_extra_0.atoms);
        assert_eq!(view_raw_0.screen, view_def_0.screen);
        assert_eq!(view_raw_0.atoms.len(), json_0["atoms"].as_array().unwrap().len());
        assert_eq!(view_raw_0.screen.len(), 1);
        assert_eq!(view_raw_0.screen[0].screen_loc, "1,1");
        assert_eq!(
            view_raw_0.extras.sight_shade.as_ref().map(|m| m.to_hex()),
            json_0["sightShade"].as_str().map(str::to_owned)
        );
        assert_eq!(
            view_raw_0.extras.sight_opaque.as_ref().map(|m| m.to_hex()),
            json_0["sightOpaque"].as_str().map(str::to_owned)
        );

        // Step 1: Move all mobs 1 tile East + open crate + update HUD icon_state -> delta frame!
        let next_turf = *vm.grid.get(&(7, 6, 1)).unwrap();
        for c in [c_raw, c_def, c_json, c_extra] {
            let mob = vm.client_mob(c).unwrap();
            vm.relocate(mob, Some(next_turf));
            vm.set_var(&Value::Ref(mob), "dir", Value::Num(4.0)).unwrap();
        }
        let crate_id = vm
            .obj(next_turf)
            .unwrap()
            .contents
            .iter()
            .find(|&id| vm.obj(id).is_some_and(|o| o.kind == Kind::Obj))
            .unwrap();
        vm.set_var(&Value::Ref(crate_id), "icon_state", Value::str("open"))
            .unwrap();
        vm.set_var(&Value::Ref(hud), "icon_state", Value::str("active"))
            .unwrap();

        // Also send a non-view JSON control message (`chat`) to verify JSON control messages
        // interleave cleanly with binary DMRB view frames on both raw & deflate WS sockets.
        for c in [c_raw, c_def] {
            vm.clients[&c]
                .out
                .send(r#"{"t":"chat","text":"hello binary"}"#.into())
                .unwrap();
        }

        vm.send_views();

        let mut saw_chat_raw = false;
        let pkt_raw_1 = loop {
            match ws_bin_raw.read().unwrap() {
                Message::Text(t) if t.contains("hello binary") => saw_chat_raw = true,
                Message::Text(_) => {}
                Message::Binary(b) => break b,
                other => panic!("unexpected frame: {other:?}"),
            }
        };
        assert!(saw_chat_raw, "raw ?view=bin socket must still receive JSON control messages");

        let mut saw_chat_def = false;
        let pkt_def_1 = loop {
            match ws_bin_def.read().unwrap() {
                Message::Binary(b) => {
                    let bytes = inflate_ws_frame(&mut def_inflater, &b);
                    if bytes.starts_with(b"DMRB") {
                        break bytes;
                    }
                    let txt = String::from_utf8(bytes).unwrap();
                    if txt.contains("hello binary") {
                        saw_chat_def = true;
                    }
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        };
        assert!(saw_chat_def, "deflate ?view=binary socket must still receive JSON control messages");

        let pkt_extra_1 = read_dmrb_raw(&mut ws_bin_extra);
        let json_1 = read_json_view(&mut ws_json);
        assert_eq!(json_1["t"], "view_delta");

        let (hdr_raw_1, flags_raw_1) = peek_header(&pkt_raw_1).unwrap();
        let (hdr_def_1, flags_def_1) = peek_header(&pkt_def_1).unwrap();
        assert_eq!(flags_raw_1 & FLAG_DELTA, FLAG_DELTA);
        assert_eq!(flags_def_1 & FLAG_DELTA, FLAG_DELTA);
        assert_eq!(flags_def_1 & FLAG_COMPRESSED_DEFLATE, 0);
        assert_eq!((hdr_raw_1.seq, hdr_def_1.seq), (2, 2));
        assert_eq!((hdr_raw_1.eye_x, hdr_raw_1.eye_y), (7, 6));

        let view_raw_1 = dec_raw.decode_and_apply(&pkt_raw_1).unwrap();
        let view_def_1 = dec_def.decode_and_apply(&pkt_def_1).unwrap();
        let view_extra_1 = dec_extra.decode_and_apply(&pkt_extra_1).unwrap();
        assert_eq!(view_raw_1.atoms, view_def_1.atoms);
        assert_eq!(view_raw_1.atoms, view_extra_1.atoms);
        assert_eq!(view_raw_1.screen, view_def_1.screen);

        let crate_row = view_raw_1
            .atoms
            .iter()
            .find(|a| a.id == crate_id.0)
            .expect("crate present in delta");
        assert_eq!(app_to_json(&crate_row.app)["s"], "open");
        assert_eq!(app_to_json(&crate_row.app)["c"], "#88aacc");
        assert_eq!(app_to_json(&view_raw_1.screen[0].app)["s"], "active");

        let _ = ws_bin_raw.close(None);
        let _ = ws_bin_def.close(None);
        let _ = ws_json.close(None);
        let _ = ws_bin_extra.close(None);
    }
    parallel::set_test_view_threads(None);
}

#[test]
fn push_am_and_pull_emit_matching_smooth_glide_over_json_poses_and_dmrb() {
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, atomic::AtomicU64};
    use std::time::Duration;
    use tungstenite::Message;
    use dmrun_protocol::binary_view::BinaryViewStreamDecoder;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("push_pull_glide.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 12
    maxy = 12
    maxz = 1
    tick_lag = 0.5
/turf/floor
    icon = 'floor.dmi'
    icon_state = "floor"
/turf/Enter(atom/movable/mover)
    for(var/atom/movable/thing in contents)
        if(thing == mover) continue
        if(thing.density && mover.density)
            mover.Bump(thing)
            return 0
    return 1
/atom/movable
    glide_size = 8
    animate_movement = 2
    var/atom/movable/pulling
/atom/movable/Move(atom/newloc, direction, glide_size_override = 0, update_dir = 1)
    if(!newloc || newloc == loc) return 0
    if(!newloc.Enter(src)) return 0
    loc = newloc
    if(direction) dir = direction
    return 1
/atom/movable/Move(atom/newloc, direct, glide_size_override = 0, update_dir = 1)
    var/turf/old_turf = loc
    if(glide_size_override && glide_size != glide_size_override)
        glide_size = glide_size_override
    . = ..()
    if(. && pulling)
        pulling.Move(old_turf, get_dir(pulling, old_turf), glide_size)
    if(glide_size_override)
        glide_size = glide_size_override
/obj/crate
    icon = 'crate.dmi'
    icon_state = "crate"
    density = 1
/mob/player
    icon = 'mob.dmi'
    icon_state = "human"
    density = 1
    var/now_pushing = 0
/mob/player/Bump(atom/A)
    if(now_pushing || !istype(A, /atom/movable)) return
    var/atom/movable/AM = A
    now_pushing = 1
    var/d = get_dir(src, AM)
    if(AM.Move(get_step(AM.loc, d), d, glide_size))
        Move(get_step(loc, d), d)
    now_pushing = 0
/client/Move(new_loc, direct)
    mob.glide_size = 10.5
    . = ..()
    mob.glide_size = 10.5
/world/New()
    for(var/x = 1 to maxx)
        for(var/y = 1 to maxy)
            new /turf/floor(locate(x, y, 1))
    var/obj/crate/C = new(locate(6, 5, 1))
    C.tag = "crate"
/client/New()
    mob = new /mob/player(locate(5, 5, 1))
    mob.tag = "player"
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
    let open = |q: &str| {
        let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        tungstenite::client(format!("ws://{addr}/?{q}"), stream).unwrap().0
    };
    let mut ws_json = open("key=PushJ&view=delta&appearances=cache&order=runs&poses=1");
    let mut ws_bin = open("key=PushB&view=bin&poses=1");
    let clients = connect_in_order(&mut vm, &recv, timeout, ["PushJ", "PushB"]);
    let pusher_client = clients[0];
    let pusher_mob = vm.client_mob(pusher_client).unwrap();
    let crate_id = vm.tags["crate"];
    // Keep both viewers at (5, 5) watching the same push/pull.
    vm.relocate(pusher_mob, vm.grid.get(&(5, 5, 1)).copied());
    vm.send_views();

    let read_json = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
        if let Message::Text(t) = ws.read().unwrap() {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["t"] == "view" || v["t"] == "view_delta" { break v; }
        }
    };
    let read_dmrb = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
        if let Message::Binary(b) = ws.read().unwrap() {
            if b.starts_with(b"DMRB") { break b; }
        }
    };

    let mut dec = BinaryViewStreamDecoder::default();
    let _j0 = read_json(&mut ws_json);
    let b0 = dec.decode_and_apply(&read_dmrb(&mut ws_bin)).unwrap();
    let c0 = b0.atoms.iter().find(|a| a.id == crate_id.0).unwrap();
    assert_eq!((c0.x, c0.y, c0.glide), (6, 5, Some(8.0)));

    // 1. Push East via client.Move (Bump -> PushAM -> crate.Move(..., glide_size) + mob.Move).
    let east_turf = *vm.grid.get(&(6, 5, 1)).unwrap();
    vm.call_proc_pos(
        Value::Ref(pusher_client),
        sym::MOVE,
        "Move",
        &[Value::Ref(east_turf), Value::Num(4.0)],
        Value::Ref(pusher_mob),
    ).unwrap();
    vm.send_views();

    let j_push = read_json(&mut ws_json);
    assert_eq!(j_push["t"], "view_delta");
    let poses = j_push["poses"].as_array().expect("push should emit poses");
    let crate_pose = poses.iter().find(|p| p[0] == crate_id.0).expect("crate pose on push");
    assert_eq!(crate_pose, &serde_json::json!([crate_id.0, 7, 5, 0, 0, 4, 10.5]));

    let b_push = dec.decode_and_apply(&read_dmrb(&mut ws_bin)).unwrap();
    let c_push = b_push.atoms.iter().find(|a| a.id == crate_id.0).unwrap();
    let m_push = b_push.atoms.iter().find(|a| a.id == pusher_mob.0).unwrap();
    assert_eq!((c_push.x, c_push.y, c_push.glide), (7, 5, Some(10.5)));
    assert_eq!((m_push.x, m_push.y, m_push.glide), (6, 5, Some(10.5)));

    // 2. Pull West: attach crate to mob.pulling and step West; crate must glide identically with 10.5.
    vm.set_var(&Value::Ref(pusher_mob), "pulling", Value::Ref(crate_id)).unwrap();
    let west_turf = *vm.grid.get(&(5, 5, 1)).unwrap();
    vm.call_proc_pos(
        Value::Ref(pusher_client),
        sym::MOVE,
        "Move",
        &[Value::Ref(west_turf), Value::Num(8.0)],
        Value::Ref(pusher_mob),
    ).unwrap();
    vm.send_views();

    let j_pull = read_json(&mut ws_json);
    let poses_pull = j_pull["poses"].as_array().expect("pull should emit poses");
    let crate_pull_pose = poses_pull.iter().find(|p| p[0] == crate_id.0).expect("crate pose on pull");
    assert_eq!(crate_pull_pose, &serde_json::json!([crate_id.0, 6, 5, 0, 0, 8, 10.5]));

    let b_pull = dec.decode_and_apply(&read_dmrb(&mut ws_bin)).unwrap();
    let c_pull = b_pull.atoms.iter().find(|a| a.id == crate_id.0).unwrap();
    assert_eq!((c_pull.x, c_pull.y, c_pull.glide), (6, 5, Some(10.5)));

    let _ = ws_json.close(None);
    let _ = ws_bin.close(None);
}

#[test]
fn long_range_scope_streams_shifted_view_and_keeps_walls_opaque() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("scope.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 60
    maxy = 50
    maxz = 1
    view = "19x15"
/turf
    icon = 'floor.dmi'
/turf/wall
    opacity = 1
/obj/marker
    icon = 'marker.dmi'
/mob/Login()
    ..()
    loc = locate(10, 10, 1)
    var/obj/marker/north = new(locate(10, 40, 1))
    north.tag = "north"
    new /turf/wall(locate(10, 41, 1))
    var/obj/marker/hidden = new(locate(10, 42, 1))
    hidden.tag = "hidden"
    var/obj/marker/east = new(locate(48, 10, 1))
    east.tag = "east"
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let peer = join(&mut vm, "Scope", false);
    let client = Value::Ref(peer.id);
    let markers = |vm: &mut Vm| {
        vm.send_views();
        let packet = peer.rx.try_iter().find(|s| s.starts_with("{\"t\":\"view\"")).unwrap();
        let view: serde_json::Value = serde_json::from_str(&packet).unwrap();
        let rows = view["atoms"].as_array().unwrap();
        ["north", "hidden", "east"].map(|tag| rows.iter().any(|row| row[0] == vm.tags[tag].0))
    };
    assert_eq!(markers(&mut vm), [false, false, false]);
    vm.set_var(&client, "pixel_y", Value::Num(960.0)).unwrap();
    assert_eq!(markers(&mut vm), [true, false, false]);
    vm.set_var(&client, "pixel_y", Value::Num(0.0)).unwrap();
    vm.set_var(&client, "pixel_x", Value::Num(1216.0)).unwrap();
    assert_eq!(markers(&mut vm), [false, false, true]);

    // Preserve the per-axis limit, the sight budget and the small-view clamp.
    vm.set_var(&client, "pixel_x", Value::Num(-100_000.0)).unwrap();
    vm.set_var(&client, "pixel_y", Value::Num(-100_000.0)).unwrap();
    assert_eq!(vm.client_eye_tile_shift(peer.id, (32, 32), vm.time), (-38, 0, -30, 0));
    vm.set_var(&client, "view", Value::Num(30.0)).unwrap();
    assert_eq!(vm.client_eye_tile_shift(peer.id, (32, 32), vm.time), (-18, 0, -18, 0));
    vm.set_var(&client, "view", Value::Num(2.0)).unwrap();
    assert_eq!(vm.client_eye_tile_shift(peer.id, (32, 32), vm.time), (-16, 0, -16, 0));
}

#[test]
fn client_pixel_offset_and_animate_expand_pvs_preserve_los_and_stream_json_and_dmrb() {
    use dmrun_protocol::binary_view::{decode_view_frame, frame_to_json, BinaryViewStreamDecoder};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{atomic::AtomicU64, Arc};
    use std::time::Duration;
    use tungstenite::Message;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("peering.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 40
    maxy = 12
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
/turf/wall
    icon = 'wall.dmi'
    opacity = 1
/obj/beacon
    icon = 'beacon.dmi'
/obj/hidden_crate
    icon = 'crate.dmi'
/obj/too_far
    icon = 'far.dmi'
/world/New()
    ..()
    var/obj/beacon/B = new(locate(11, 6, 1))
    B.tag = "beacon"
    var/mutable_appearance/glow = new()
    glow.icon = 'beacon.dmi'
    glow.icon_state = "glow"
    glow.mouse_opacity = 0
    B.overlays += glow
    // Place an opaque wall at (12, 6) and a hidden crate behind it at (13, 6).
    new /turf/wall(locate(12, 6, 1))
    var/obj/hidden_crate/H = new(locate(13, 6, 1))
    H.tag = "hidden"
    // Place an object 25 tiles east (> 2 + 16 clamp = 18 tiles away from x=6).
    var/obj/too_far/F = new(locate(31, 6, 1))
    F.tag = "too_far"
/mob/Login()
    ..()
    loc = locate(6, 6, 1)
"#,
    )
    .unwrap();

    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let beacon_id = vm.tags["beacon"];
    let hidden_id = vm.tags["hidden"];
    let too_far_id = vm.tags["too_far"];

    let (events, recv) = channel();
    let addr = (0..5)
        .find_map(|_| {
            let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                .ok()
                .map(|_| addr)
        })
        .expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let open = |q: &str| {
        let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        tungstenite::client(format!("ws://{addr}/?{q}"), stream).unwrap().0
    };
    let mut ws_json = open("key=PeerJ&view=delta&sight=shade&appearances=cache&order=runs");
    let mut ws_bin = open("key=PeerB&view=bin&sight=shade");
    // Add 2 extra idle viewers so total browser_count >= 4, exercising parallel view fanout too.
    let mut ws_idle1 = open("key=Idle1&view=delta");
    let mut ws_idle2 = open("key=Idle2&view=delta");
    let clients = connect_in_order(&mut vm, &recv, timeout, ["PeerJ", "PeerB", "Idle1", "Idle2"]);
    let client_j = clients[0];
    let client_b = clients[1];

    let read_json = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
        if let Message::Text(t) = ws.read().unwrap() {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["t"] == "view" || v["t"] == "view_delta" {
                break v;
            }
        }
    };
    let read_dmrb = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
        if let Message::Binary(b) = ws.read().unwrap() {
            if b.starts_with(b"DMRB") {
                break b;
            }
        }
    };

    parallel::set_test_view_threads(Some(2));
    let mut dec = BinaryViewStreamDecoder::default();

    // 1. Initial unshifted view: rx=2, ry=2 (5x5 -> 25 bits -> 7 hex nibbles). Beacon at (11,6) is out of range.
    vm.send_views();
    let j0 = read_json(&mut ws_json);
    assert!(j0.get("eyePixel").is_none());
    assert!(j0.get("clientAnim").is_none());
    assert!(!vm.view_contains(client_j, beacon_id));
    let b0_raw = read_dmrb(&mut ws_bin);
    let b0_frame = decode_view_frame(&b0_raw).unwrap();
    assert_eq!(b0_frame.extras.eye_pixel, None);
    assert_eq!(b0_frame.extras.client_anim, None);
    let b0 = dec.apply(&b0_frame).unwrap();
    assert!(!b0.atoms.iter().any(|a| a.id == beacon_id.0));
    let _ = read_json(&mut ws_idle1);
    let _ = read_json(&mut ws_idle2);

    // 2. Peer East by 6 tiles via animate(client, pixel_x = 192, pixel_y = 0, time = 11, easing = 3).
    // Beacon at x=11 (dx=+5) is in clear LOS, wall at x=12 blocks hidden crate at x=13!
    vm.time = 50.0;
    for &c in &[client_j, client_b] {
        let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
        vm.native_animate(
            &mut frame,
            vec![
                (None, Value::Ref(c)),
                (Some("pixel_x".into()), Value::Num(192.0)),
                (Some("pixel_y".into()), Value::Num(0.0)),
                (Some("time".into()), Value::Num(11.0)),
                (Some("easing".into()), Value::Num(3.0)),
            ],
        )
        .unwrap();
    }
    vm.send_views();
    let j1 = read_json(&mut ws_json);
    assert_eq!(j1["eyePixel"], serde_json::json!([192.0, 0.0]));
    assert_eq!(j1["wt"], 50.0);
    let anim = j1["clientAnim"].as_array().expect("clientAnim array");
    assert_eq!(anim.len(), 1);
    assert_eq!(anim[0]["s"], 50);
    assert_eq!(anim[0]["st"][0]["t"], 11);
    assert_eq!(anim[0]["st"][0]["e"], 3);
    assert_eq!(
        anim[0]["st"][0]["v"],
        serde_json::json!([["x", 0, 192], ["y", 0, 0]])
    );
    // sightShade / sightOpaque hex length must remain exact for nominal 5x5 = 25 bits = 7 hex nibbles!
    if let Some(shade) = j1["sightShade"].as_str() {
        assert_eq!(shade.len(), 7, "sightShade must stay 5x5 (7 hex nibbles)");
    }
    if let Some(opaque) = j1["sightOpaque"].as_str() {
        assert_eq!(opaque.len(), 7, "sightOpaque must stay 5x5 (7 hex nibbles)");
    }
    assert!(vm.view_contains(client_j, beacon_id), "peered hallway beacon must be streamed");
    assert!(!vm.view_contains(client_j, hidden_id), "crate behind wall must stay occluded");

    let b1_raw = read_dmrb(&mut ws_bin);
    let b1_frame = decode_view_frame(&b1_raw).unwrap();
    assert_eq!(b1_frame.extras.eye_pixel, Some([192.0, 0.0]));
    assert!(b1_frame.extras.client_anim.is_some());
    let b1_json = frame_to_json(&b1_frame);
    assert_eq!(b1_json["eyePixel"], serde_json::json!([192, 0]));
    assert_eq!(b1_json["clientAnim"], j1["clientAnim"]);
    if let Some(shade) = b1_frame.extras.sight_shade.as_ref() {
        assert_eq!(shade.nibbles, 7);
    }
    let b1 = dec.apply(&b1_frame).unwrap();
    let bin_beacon = b1.atoms.iter().find(|a| a.id == beacon_id.0).expect("beacon in DMRB view");
    // Also verify child overlay mouse_opacity = 0 round-tripped through DMRB!
    let overlays = bin_beacon.app.overlays.as_ref().expect("beacon overlays");
    let dmrun_protocol::binary_view::LayerRef::Inline(glow_app) = &overlays[0] else {
        panic!("expected resolved inline overlay");
    };
    assert_eq!(glow_app.mouse_opacity, Some(0.0));
    assert!(!b1.atoms.iter().any(|a| a.id == hidden_id.0));

    // 3. Slide back to [0, 0] via animate(client, pixel_x = 0, pixel_y = 0, time = 2, easing = 3).
    // eyePixel is omitted (target is [0, 0]), clientAnim is present (192 -> 0), and beacon stays streamed during slide-back!
    vm.time = 55.0;
    for &c in &[client_j, client_b] {
        let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
        vm.native_animate(
            &mut frame,
            vec![
                (None, Value::Ref(c)),
                (Some("pixel_x".into()), Value::Num(0.0)),
                (Some("pixel_y".into()), Value::Num(0.0)),
                (Some("time".into()), Value::Num(2.0)),
                (Some("easing".into()), Value::Num(3.0)),
            ],
        )
        .unwrap();
    }
    vm.send_views();
    let j2 = read_json(&mut ws_json);
    assert!(j2.get("eyePixel").is_none(), "eyePixel must be omitted when target is [0, 0]");
    assert_eq!(
        j2["clientAnim"][0]["st"][0]["v"],
        serde_json::json!([["x", 192, 0], ["y", 0, 0]])
    );
    assert!(vm.view_contains(client_j, beacon_id), "peered tiles stay streamed while sliding back");
    let b2_frame = decode_view_frame(&read_dmrb(&mut ws_bin)).unwrap();
    assert_eq!(b2_frame.extras.eye_pixel, None);
    assert!(b2_frame.extras.client_anim.is_some());
    let b2 = dec.apply(&b2_frame).unwrap();
    assert!(b2.atoms.iter().any(|a| a.id == beacon_id.0));

    // 4. After slide-back expires (wt >= 57.0), clientAnim clears and PVS shrinks back to nominal 5x5!
    vm.time = 58.0;
    vm.send_views();
    let j3 = read_json(&mut ws_json);
    assert!(j3.get("eyePixel").is_none());
    assert!(j3.get("clientAnim").is_none(), "expired clientAnim must be cleared");
    assert!(!vm.view_contains(client_j, beacon_id), "beacon must leave view after slide-back finishes");
    let b3_frame = decode_view_frame(&read_dmrb(&mut ws_bin)).unwrap();
    assert_eq!(b3_frame.extras.eye_pixel, None);
    assert_eq!(b3_frame.extras.client_anim, None);
    let b3 = dec.apply(&b3_frame).unwrap();
    assert!(!b3.atoms.iter().any(|a| a.id == beacon_id.0));

    // 5. Direct client.pixel_w + pixel_x and clamping: huge offset clamps safely to +-16 tiles (so x=31 is never streamed).
    vm.set_var(&Value::Ref(client_j), "pixel_x", Value::Num(128.0)).unwrap();
    vm.set_var(&Value::Ref(client_j), "pixel_w", Value::Num(64.0)).unwrap();
    vm.set_var(&Value::Ref(client_j), "pixel_z", Value::Num(-32.0)).unwrap();
    vm.send_views();
    let j4 = read_json(&mut ws_json);
    assert_eq!(j4["eyePixel"], serde_json::json!([192.0, -32.0]));
    assert!(vm.view_contains(client_j, beacon_id));

    vm.set_var(&Value::Ref(client_j), "pixel_x", Value::Num(100_000.0)).unwrap();
    vm.send_views();
    let _j5 = read_json(&mut ws_json);
    assert!(!vm.view_contains(client_j, too_far_id), "PVS expansion must clamp safely to +-16 tiles");

    parallel::set_test_view_threads(None);
    let _ = ws_json.close(None);
    let _ = ws_bin.close(None);
    let _ = ws_idle1.close(None);
    let _ = ws_idle2.close(None);
}

#[test]
fn area_weather_overlays_emit_mouse_opacity_zero_in_json_and_dmrb() {
    use dmrun_protocol::binary_view::{decode_view_frame, BinaryViewStreamDecoder, LayerRef};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{atomic::AtomicU64, Arc};
    use std::time::Duration;
    use tungstenite::Message;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("lavaland_weather.dme");
    std::fs::write(
        &dme,
        r#"
/area/lavaland
    icon = 'areas.dmi'
    icon_state = "lava"
    invisibility = 20
    plane = -12
/turf/floor
    icon = 'floor.dmi'
    icon_state = "basalt"
/obj/weather_particles
    icon = 'weather.dmi'
    icon_state = "fire_rain_particles"
    plane = 1
/obj/weather_rain
    icon = 'weather.dmi'
    icon_state = "fire_rain"
    plane = 2
/obj/weather_glow
    icon = 'weather.dmi'
    icon_state = "fire_rain_glow"
    plane = 26
/obj/area_clickable
    icon = 'button.dmi'
    icon_state = "switch"
    mouse_opacity = 2
/mob
    icon = 'mob.dmi'
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 1
    turf = /turf/floor
    area = /area/lavaland
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#,
    )
    .unwrap();

    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let (events, recv) = channel();
    let addr = (0..5)
        .find_map(|_| {
            let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                .ok()
                .map(|_| addr)
        })
        .expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let open = |q: &str| {
        let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        tungstenite::client(format!("ws://{addr}/?{q}"), stream).unwrap().0
    };
    let mut ws_json = open("key=MinerJ&view=delta");
    let mut ws_bin = open("key=MinerB&view=bin");
    for _ in 0..2 {
        let crate::net::NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else {
            panic!("expected login");
        };
        let _ = vm.connect(&login, out);
    }

    let read_json = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
        if let Message::Text(line) = ws.read().unwrap() {
            let msg: serde_json::Value = serde_json::from_str(&line).unwrap();
            if msg["t"] == "view" || msg["t"] == "view_delta" {
                break msg;
            }
        }
    };
    let read_dmrb = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
        if let Message::Binary(bytes) = ws.read().unwrap() {
            if bytes.starts_with(b"DMRB") {
                break bytes;
            }
        }
    };

    let mut dec = BinaryViewStreamDecoder::default();
    let turf_id = vm.grid.get(&(3, 3, 1)).copied().unwrap();
    let area_id = vm.obj(turf_id).unwrap().loc.unwrap();

    // 1. Idle invisible area emits no overlay wrapper in either JSON or DMRB.
    vm.send_views();
    let j0 = read_json(&mut ws_json);
    let turf_j0 = j0["atoms"].as_array().unwrap().iter().find(|r| r[0] == turf_id.0).unwrap();
    assert!(turf_j0[5].get("o").is_none(), "idle invisible area must stay omitted: {turf_j0}");
    let b0 = dec.apply(&decode_view_frame(&read_dmrb(&mut ws_bin)).unwrap()).unwrap();
    let turf_b0 = b0.atoms.iter().find(|a| a.id == turf_id.0).unwrap();
    assert!(turf_b0.app.overlays.is_none(), "idle invisible area must stay omitted in DMRB");

    // 2. Add Lavaland weather overlays (planes 1, 2, 26) plus a clickable vis_contents movable.
    let w_particles = vm.instantiate(vm.find_type("/obj/weather_particles").unwrap()).unwrap();
    let w_rain = vm.instantiate(vm.find_type("/obj/weather_rain").unwrap()).unwrap();
    let w_glow = vm.instantiate(vm.find_type("/obj/weather_glow").unwrap()).unwrap();
    let clickable = vm.instantiate(vm.find_type("/obj/area_clickable").unwrap()).unwrap();
    let ov_list = vm.get_var(&Value::Ref(area_id), "overlays").unwrap();
    vm.call_value_method(
        ov_list,
        "Add",
        vec![Value::Ref(w_particles), Value::Ref(w_rain), Value::Ref(w_glow)],
    )
    .unwrap();
    assert!(vm.vis_link_at(area_id, &Value::Ref(clickable), None));

    vm.send_views();

    // Verify JSON wire packet: area wrapper has "m": 0, weather children present, vis_contents child keeps "vi" and "m": 2.
    let j1 = read_json(&mut ws_json);
    let turf_j1 = j1["atoms"].as_array().unwrap().iter().find(|r| r[0] == turf_id.0).unwrap();
    let area_j = &turf_j1[5]["o"][0];
    assert!(area_j.get("i").is_none(), "invisible area base icon stays suppressed: {area_j}");
    assert_eq!(area_j["m"], 0.0, "area overlay wrapper must emit m=0 in JSON: {area_j}");
    let children_j = area_j["o"].as_array().unwrap();
    assert_eq!(children_j.len(), 4, "expected 3 weather overlays + 1 vis_contents child: {area_j}");
    assert_eq!(children_j[0]["p"], 1.0);
    assert_eq!(children_j[1]["p"], 2.0);
    assert_eq!(children_j[2]["p"], 26.0);
    assert_eq!(children_j[3]["vi"], clickable.0);
    assert_eq!(children_j[3]["m"], 2.0);

    // Verify DMRB binary roundtrip preserves m=0 on the area overlay wrapper and vi/m=2 on the clickable child.
    let b1_frame = decode_view_frame(&read_dmrb(&mut ws_bin)).unwrap();
    let b1 = dec.apply(&b1_frame).unwrap();
    let turf_b1 = b1.atoms.iter().find(|a| a.id == turf_id.0).unwrap();
    let turf_overlays = turf_b1.app.overlays.as_ref().expect("turf overlays in DMRB");
    let LayerRef::Inline(area_b) = &turf_overlays[0] else {
        panic!("expected resolved inline area overlay in DMRB");
    };
    assert_eq!(area_b.icon, None);
    assert_eq!(area_b.mouse_opacity, Some(0.0), "area overlay wrapper must emit m=0 in DMRB");
    let children_b = area_b.overlays.as_ref().expect("area overlay children in DMRB");
    assert_eq!(children_b.len(), 4);
    fn unwrap_layer(layer: &LayerRef) -> &dmrun_protocol::binary_view::BinaryApp {
        match layer {
            LayerRef::Inline(app) => app,
            other => panic!("expected resolved inline layer, got {other:?}"),
        }
    }
    assert_eq!(unwrap_layer(&children_b[0]).plane, Some(1.0));
    assert_eq!(unwrap_layer(&children_b[1]).plane, Some(2.0));
    assert_eq!(unwrap_layer(&children_b[2]).plane, Some(26.0));
    let click_b = unwrap_layer(&children_b[3]);
    assert_eq!(click_b.vi, Some(clickable.0));
    assert_eq!(click_b.mouse_opacity, Some(2.0));

    let _ = ws_json.close(None);
    let _ = ws_bin.close(None);
}

#[test]
fn subtile_recoil_keeps_parallel_path_los_pvs_and_departing_ground() {
    use dmrun_protocol::binary_view::{decode_view_frame, BinaryViewStreamDecoder};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{atomic::AtomicU64, Arc};
    use std::time::Duration;
    use tungstenite::Message;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("recoil.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 20
    maxy = 12
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
/obj/edge_marker
    icon = 'marker.dmi'
/world/New()
    ..()
    var/obj/edge_marker/M = new(locate(10, 6, 1))
    M.tag = "edge_marker"
/mob/Login()
    ..()
    loc = locate(6, 6, 1)
"#,
    )
    .unwrap();

    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let marker_id = vm.tags["edge_marker"];

    let (events, recv) = channel();
    let addr = (0..5)
        .find_map(|_| {
            let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                .ok()
                .map(|_| addr)
        })
        .expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let open = |q: &str| {
        let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        tungstenite::client(format!("ws://{addr}/?{q}"), stream).unwrap().0
    };
    let mut ws_json = open("key=ShotJ&view=delta&sight=shade&edge=guard&appearances=cache&order=runs");
    let mut ws_bin = open("key=ShotB&view=bin&sight=shade&edge=guard");
    let mut ws_idle1 = open("key=Idle1&view=delta");
    let mut ws_idle2 = open("key=Idle2&view=delta");
    let clients = connect_in_order(&mut vm, &recv, timeout, ["ShotJ", "ShotB", "Idle1", "Idle2"]);
    let client_j = clients[0];
    let client_b = clients[1];
    let mob_j = vm.client_mob(client_j).unwrap();
    let mob_b = vm.client_mob(client_b).unwrap();

    let read_json = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
        if let Message::Text(t) = ws.read().unwrap() {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["t"] == "view" || v["t"] == "view_delta" {
                break v;
            }
        }
    };
    let read_dmrb = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
        if let Message::Binary(b) = ws.read().unwrap() {
            if b.starts_with(b"DMRB") {
                break b;
            }
        }
    };

    parallel::set_test_view_threads(Some(2));
    let mut dec = BinaryViewStreamDecoder::default();

    // 1. Initial view at (6, 6), then step 1 tile east to (7, 6) so departing_ground is populated.
    vm.send_views();
    let _ = read_json(&mut ws_json);
    let _ = dec.apply(&decode_view_frame(&read_dmrb(&mut ws_bin)).unwrap()).unwrap();
    let _ = read_json(&mut ws_idle1);
    let _ = read_json(&mut ws_idle2);

    let step_turf = *vm.grid.get(&(7, 6, 1)).unwrap();
    vm.relocate(mob_j, Some(step_turf));
    vm.relocate(mob_b, Some(step_turf));
    vm.send_views();
    let _ = read_json(&mut ws_json);
    let _ = dec.apply(&decode_view_frame(&read_dmrb(&mut ws_bin)).unwrap()).unwrap();
    let departing_before_j = vm.clients[&client_j].last_snapshot.as_ref().unwrap().departing_ground.len();
    let departing_before_b = vm.clients[&client_b].last_snapshot.as_ref().unwrap().departing_ground.len();
    assert!(departing_before_j > 0 && departing_before_b > 0, "expected departing_ground after 1-tile step");
    // At (7, 6) with rx=2, nominal view spans x=5..=9, so edge_marker at x=10 is 1 tile outside.
    assert!(!vm.view_contains(client_j, marker_id));

    // 2. Fire a weapon with sub-tile recoil_camera (pixel_x = 4, pixel_y = -3.2 <= 8 px).
    vm.time = 20.0;
    for &c in &[client_j, client_b] {
        let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
        vm.native_animate(
            &mut frame,
            vec![
                (None, Value::Ref(c)),
                (Some("pixel_x".into()), Value::Num(4.0)),
                (Some("pixel_y".into()), Value::Num(-3.2)),
                (Some("time".into()), Value::Num(1.0)),
            ],
        )
        .unwrap();
    }
    assert_eq!(vm.client_eye_tile_shift(client_j, (32, 32), 20.0), (0, 0, 0, 0));
    assert_eq!(vm.client_eye_tile_shift(client_b, (32, 32), 20.0), (0, 0, 0, 0));

    vm.send_views();
    let j_recoil = read_json(&mut ws_json);
    assert_eq!(j_recoil["eyePixel"], serde_json::json!([4.0, -3.2]));
    assert!(j_recoil["clientAnim"].is_array(), "JSON parallel path must emit clientAnim");
    assert!(!vm.view_contains(client_j, marker_id), "sub-tile recoil must not expand PVS");
    assert_eq!(
        vm.clients[&client_j].last_snapshot.as_ref().unwrap().departing_ground.len(),
        departing_before_j,
        "sub-tile recoil must preserve departing_ground",
    );

    let b_recoil_frame = decode_view_frame(&read_dmrb(&mut ws_bin)).unwrap();
    assert_eq!(b_recoil_frame.extras.eye_pixel, Some([4.0, -3.2]));
    assert!(b_recoil_frame.extras.client_anim.is_some(), "DMRB parallel path must emit clientAnim");
    let b_recoil = dec.apply(&b_recoil_frame).unwrap();
    assert!(!b_recoil.atoms.iter().any(|a| a.id == marker_id.0));
    assert_eq!(
        vm.clients[&client_b].last_snapshot.as_ref().unwrap().departing_ground.len(),
        departing_before_b,
    );

    // 3. After recoil animation expires and pixel offsets return to 0, parallel path clears clientAnim cleanly.
    vm.time = 22.0;
    for &c in &[client_j, client_b] {
        vm.set_var(&Value::Ref(c), "pixel_x", Value::Num(0.0)).unwrap();
        vm.set_var(&Value::Ref(c), "pixel_y", Value::Num(0.0)).unwrap();
    }
    vm.send_views();
    let j_clear = read_json(&mut ws_json);
    assert!(j_clear.get("eyePixel").is_none());
    assert!(j_clear.get("clientAnim").is_none());
    let b_clear_frame = decode_view_frame(&read_dmrb(&mut ws_bin)).unwrap();
    assert_eq!(b_clear_frame.extras.eye_pixel, None);
    assert_eq!(b_clear_frame.extras.client_anim, None);
    let _ = dec.apply(&b_clear_frame).unwrap();

    // 4. Boundary check: <= 8 px stays unshifted, > 8 px (e.g. 16 px) expands PVS and streams edge_marker.
    vm.set_var(&Value::Ref(client_j), "pixel_x", Value::Num(8.0)).unwrap();
    assert_eq!(vm.client_eye_tile_shift(client_j, (32, 32), 22.0), (0, 0, 0, 0));
    vm.set_var(&Value::Ref(client_j), "pixel_x", Value::Num(16.0)).unwrap();
    assert_eq!(vm.client_eye_tile_shift(client_j, (32, 32), 22.0), (0, 1, 0, 0));
    vm.send_views();
    let j_pan = read_json(&mut ws_json);
    assert_eq!(j_pan["eyePixel"], serde_json::json!([16.0, 0.0]));
    assert!(vm.view_contains(client_j, marker_id), "deliberate >8px camera shift must expand PVS");

    parallel::set_test_view_threads(None);
    let _ = ws_json.close(None);
    let _ = ws_bin.close(None);
    let _ = ws_idle1.close(None);
    let _ = ws_idle2.close(None);
}

#[test]
fn camera_eye_cursor_image_emits_despite_invisible_eye_and_gates_image_invisibility_and_los() {
    use dmrun_protocol::binary_view::{decode_view_frame, BinaryViewStreamDecoder};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{atomic::AtomicU64, Arc};
    use std::time::Duration;
    use tungstenite::Message;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("camera_eye_cursor.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 12
    maxy = 12
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
    icon_state = "floor"
/turf/wall
    icon = 'wall.dmi'
    icon_state = "wall"
    opacity = 1
/mob/eye/camera/remote/xenobio
    icon = 'camera.dmi'
    icon_state = "eye"
    invisibility = 60
/obj/invisible_marker
    icon = 'marker.dmi'
    icon_state = "m"
    invisibility = 60
/obj/container
    icon = 'crate.dmi'
    icon_state = "crate"
/obj/inside_item
    icon = 'item.dmi'
    icon_state = "item"
    invisibility = 60
/mob/viewer
    icon = 'human.dmi'
    icon_state = "human"
    see_invisible = 25
/world/New()
    ..()
    new /turf/wall(locate(7, 6, 1))
    var/obj/invisible_marker/M = new(locate(8, 6, 1))
    M.tag = "behind_wall"
    var/obj/container/C = new(locate(6, 7, 1))
    C.tag = "container"
    var/obj/inside_item/I = new(C)
    I.tag = "inside_item"
/client/New()
    mob = new /mob/viewer(locate(2, 2, 1))
"#,
    )
    .unwrap();

    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let behind_wall = vm.tags["behind_wall"];
    let inside_item = vm.tags["inside_item"];

    let (events, recv) = channel();
    let addr = (0..5)
        .find_map(|_| {
            let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                .ok()
                .map(|_| addr)
        })
        .expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let open = |q: &str| {
        let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        tungstenite::client(format!("ws://{addr}/?{q}"), stream).unwrap().0
    };
    let mut ws_json = open("key=CamJ&view=delta&appearances=cache&order=runs");
    let mut ws_bin = open("key=CamB&view=bin");
    for _ in 0..2 {
        let crate::net::NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else {
            panic!("expected connect");
        };
        vm.connect(&login, out);
    }
    // WebSocket workers can deliver Connect out of order. Keep image indices in JSON, DMRB order.
    let clients = [
        vm.client_by_key("CamJ").expect("JSON client"),
        vm.client_by_key("CamB").expect("DMRB client"),
    ];

    let read_json = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
        if let Message::Text(t) = ws.read().unwrap() {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["t"] == "view" || v["t"] == "view_delta" {
                break v;
            }
        }
    };
    let read_dmrb = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
        if let Message::Binary(b) = ws.read().unwrap() {
            if b.starts_with(b"DMRB") {
                break b;
            }
        }
    };

    let eye_ty = vm.find_type("/mob/eye/camera/remote/xenobio").unwrap();
    let img_ty = vm.find_type("/image").unwrap();
    let start_turf = *vm.grid.get(&(6, 6, 1)).unwrap();

    // Wire both JSON and DMRB clients onto an invisible xenobio camera eye at (6, 6, 1)
    // with 5 client.images:
    // 1. cursor_img (invisibility=0) on eye (invisibility=60) -> MUST be emitted at (6, 6)
    // 2. tray_img (invisibility=100 / INVISIBILITY_MAXIMUM, like t_ray_scan underfloor pipe) on visible turf (6, 6) -> MUST be emitted even with see_invisible=25
    // 3. abstract_img (invisibility=101 / INVISIBILITY_ABSTRACT) on eye -> MUST NOT be emitted
    // 4. secret_img (invisibility=0) on behind_wall (invisibility=60 behind opaque wall at (7,6)) -> MUST NOT leak
    // 5. inside_img (invisibility=0) on inside_item (inside container, not on turf) -> MUST NOT leak
    let mut eyes = Vec::new();
    let mut cursor_imgs = Vec::new();
    let mut tray_imgs = Vec::new();
    let mut invis_imgs = Vec::new();
    let mut secret_imgs = Vec::new();
    let mut inside_imgs = Vec::new();
    for &c in &clients {
        let mob = vm.client_mob(c).unwrap();
        let eye = vm.instantiate(eye_ty).unwrap();
        vm.relocate(eye, Some(start_turf));
        vm.set_var(&Value::Ref(c), "eye", Value::Ref(eye)).unwrap();
        vm.set_var(&Value::Ref(c), "perspective", Value::Num(1.0)).unwrap(); // EYE_PERSPECTIVE
        vm.set_var(&Value::Ref(mob), "sight", Value::Num(SEE_TURFS as f32)).unwrap();

        let cursor = vm.instantiate(img_ty).unwrap();
        vm.set_var(&Value::Ref(cursor), "icon", Value::cached_resource("cursor.dmi")).unwrap();
        vm.set_var(&Value::Ref(cursor), "icon_state", Value::str("xenobio")).unwrap();
        vm.set_var(&Value::Ref(cursor), "loc", Value::Ref(eye)).unwrap();

        let tray = vm.instantiate(img_ty).unwrap();
        vm.set_var(&Value::Ref(tray), "icon", Value::cached_resource("pipes.dmi")).unwrap();
        vm.set_var(&Value::Ref(tray), "icon_state", Value::str("underfloor_pipe")).unwrap();
        vm.set_var(&Value::Ref(tray), "invisibility", Value::Num(100.0)).unwrap();
        vm.set_var(&Value::Ref(tray), "loc", Value::Ref(start_turf)).unwrap();

        let invis = vm.instantiate(img_ty).unwrap();
        vm.set_var(&Value::Ref(invis), "icon", Value::cached_resource("ghost_cursor.dmi")).unwrap();
        vm.set_var(&Value::Ref(invis), "icon_state", Value::str("ghost")).unwrap();
        vm.set_var(&Value::Ref(invis), "invisibility", Value::Num(101.0)).unwrap();
        vm.set_var(&Value::Ref(invis), "loc", Value::Ref(eye)).unwrap();

        let secret = vm.instantiate(img_ty).unwrap();
        vm.set_var(&Value::Ref(secret), "icon", Value::cached_resource("secret_cursor.dmi")).unwrap();
        vm.set_var(&Value::Ref(secret), "loc", Value::Ref(behind_wall)).unwrap();

        let inside = vm.instantiate(img_ty).unwrap();
        vm.set_var(&Value::Ref(inside), "icon", Value::cached_resource("inside_cursor.dmi")).unwrap();
        vm.set_var(&Value::Ref(inside), "loc", Value::Ref(inside_item)).unwrap();

        vm.set_var(
            &Value::Ref(c),
            "images",
            Value::list(vec![
                Value::Ref(cursor),
                Value::Ref(tray),
                Value::Ref(invis),
                Value::Ref(secret),
                Value::Ref(inside),
            ]),
        )
        .unwrap();
        eyes.push(eye);
        cursor_imgs.push(cursor);
        tray_imgs.push(tray);
        invis_imgs.push(invis);
        secret_imgs.push(secret);
        inside_imgs.push(inside);
    }

    let mut dec = BinaryViewStreamDecoder::default();
    vm.send_views();
    let j0 = read_json(&mut ws_json);
    let b0 = dec.apply(&decode_view_frame(&read_dmrb(&mut ws_bin)).unwrap()).unwrap();

    // 1. Cursor image on invisible eye AND t_ray_scan image (invisibility=100) on visible turf
    //    ARE emitted at (6, 6) in both JSON and DMRB while see_invisible=25;
    //    eye itself (invisibility=60) and INVISIBILITY_ABSTRACT (101) image stay hidden.
    let j0_atoms = j0["atoms"].as_array().unwrap();
    let j0_cursor = j0_atoms
        .iter()
        .find(|r| r[0] == cursor_imgs[0].0)
        .expect("cursor image on invisible camera eye must be emitted in JSON");
    assert_eq!((j0_cursor[1].as_i64(), j0_cursor[2].as_i64(), j0_cursor[3].as_i64()), (Some(6), Some(6), Some(2)));
    assert_eq!(j0_cursor[7].as_u64(), Some(u64::from(eyes[0].0)));
    let j0_tray = j0_atoms
        .iter()
        .find(|r| r[0] == tray_imgs[0].0)
        .expect("t_ray_scan client.image with invisibility=100 on visible turf must be emitted in JSON");
    assert_eq!((j0_tray[1].as_i64(), j0_tray[2].as_i64(), j0_tray[3].as_i64()), (Some(6), Some(6), Some(0)));
    assert_eq!(j0_tray[7].as_u64(), Some(u64::from(start_turf.0)));
    assert!(!j0_atoms.iter().any(|r| r[0] == eyes[0].0), "invisible eye atom itself must remain hidden");
    assert!(!j0_atoms.iter().any(|r| r[0] == invis_imgs[0].0), "image with INVISIBILITY_ABSTRACT (101) must not be emitted");
    assert!(!j0_atoms.iter().any(|r| r[0] == secret_imgs[0].0), "image on invisible obj behind opaque wall must not leak");
    assert!(!j0_atoms.iter().any(|r| r[0] == inside_imgs[0].0), "image on obj inside container must not leak");

    let b0_cursor = b0
        .atoms
        .iter()
        .find(|a| a.id == cursor_imgs[1].0)
        .expect("cursor image on invisible camera eye must be emitted in DMRB");
    assert_eq!((b0_cursor.x, b0_cursor.y, b0_cursor.rank), (6, 6, 2));
    assert_eq!(b0_cursor.image.as_ref().map(|i| i.loc), Some(eyes[1].0));
    let b0_tray = b0
        .atoms
        .iter()
        .find(|a| a.id == tray_imgs[1].0)
        .expect("t_ray_scan client.image with invisibility=100 on visible turf must be emitted in DMRB");
    assert_eq!((b0_tray.x, b0_tray.y, b0_tray.rank), (6, 6, 0));
    assert_eq!(b0_tray.image.as_ref().map(|i| i.loc), Some(start_turf.0));
    assert!(!b0.atoms.iter().any(|a| a.id == eyes[1].0));
    assert!(!b0.atoms.iter().any(|a| a.id == invis_imgs[1].0));
    assert!(!b0.atoms.iter().any(|a| a.id == secret_imgs[1].0));
    assert!(!b0.atoms.iter().any(|a| a.id == inside_imgs[1].0));

    // 2. Move camera eye onto the opaque wall at (7, 6) AND raise see_invisible=60 + SEE_OBJS:
    //    cursor follows to (7, 6), secret_img appears under SEE_OBJS, while INVISIBILITY_ABSTRACT
    //    (101) image and contained item image stay hidden.
    let wall_turf = *vm.grid.get(&(7, 6, 1)).unwrap();
    for (idx, &c) in clients.iter().enumerate() {
        let mob = vm.client_mob(c).unwrap();
        vm.relocate(eyes[idx], Some(wall_turf));
        vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(60.0)).unwrap();
        vm.set_var(&Value::Ref(mob), "sight", Value::Num((SEE_TURFS | SEE_OBJS) as f32)).unwrap();
    }
    vm.send_views();
    let j1 = read_json(&mut ws_json);
    let b1 = dec.apply(&decode_view_frame(&read_dmrb(&mut ws_bin)).unwrap()).unwrap();

    let j1_cursor = j1["atoms"].as_array().unwrap().iter().find(|r| r[0] == cursor_imgs[0].0).expect("moved cursor");
    assert_eq!((j1_cursor[1].as_i64(), j1_cursor[2].as_i64()), (Some(7), Some(6)));
    assert!(vm.view_contains(clients[0], tray_imgs[0]), "t_ray_scan image stays visible");
    assert!(!vm.view_contains(clients[0], invis_imgs[0]), "INVISIBILITY_ABSTRACT (101) image stays hidden");
    assert!(vm.view_contains(clients[0], secret_imgs[0]), "SEE_OBJS permits image on obj behind wall");
    assert!(!vm.view_contains(clients[0], inside_imgs[0]), "contained item image stays hidden");

    let b1_cursor = b1.atoms.iter().find(|a| a.id == cursor_imgs[1].0).expect("moved cursor in DMRB");
    assert_eq!((b1_cursor.x, b1_cursor.y), (7, 6));
    assert!(b1.atoms.iter().any(|a| a.id == tray_imgs[1].0));
    assert!(!b1.atoms.iter().any(|a| a.id == invis_imgs[1].0));
    assert!(b1.atoms.iter().any(|a| a.id == secret_imgs[1].0));
    assert!(!b1.atoms.iter().any(|a| a.id == inside_imgs[1].0));

    let _ = ws_json.close(None);
    let _ = ws_bin.close(None);
}

#[test]
fn sight_turf_opaque_separates_solid_walls_from_opaque_movables_with_v0113_compat() {
    use dmrun_protocol::binary_view::{decode_view_frame, BitMask};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{atomic::AtomicU64, Arc};
    use std::time::Duration;
    use tungstenite::Message;

    for threads in [1usize, 2usize] {
        parallel::set_test_view_threads(Some(threads));
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("sight_turf_opaque.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 9
    maxy = 9
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
    opacity = 0
/turf/wall
    icon = 'wall.dmi'
    opacity = 1
/obj/smoke
    icon = 'smoke.dmi'
    opacity = 1
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#,
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        // Solid opaque wall turf at (4, 3, 1); transparent turf with opaque smoke at (2, 3, 1).
        let wall_turf = *vm.grid.get(&(4, 3, 1)).unwrap();
        vm.set_var(&Value::Ref(wall_turf), "opacity", Value::Num(1.0)).unwrap();
        let smoke_turf = *vm.grid.get(&(2, 3, 1)).unwrap();
        let smoke = vm.instantiate(vm.find_type("/obj/smoke").unwrap()).unwrap();
        vm.relocate(smoke, Some(smoke_turf));

        let (events, recv) = channel();
        let addr = (0..5)
            .find_map(|_| {
                let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
                crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                    .ok()
                    .map(|_| addr)
            })
            .expect("loopback listener");
        let timeout = Duration::from_secs(4);
        let open = |q: &str| {
            let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
            stream.set_read_timeout(Some(timeout)).unwrap();
            tungstenite::client(format!("ws://{addr}/?{q}"), stream).unwrap().0
        };
        // 4 browser clients so threads=2 exercises parallel Phase2Job + LosJob fanout.
        let mut ws_json = open("key=JsonFog&view=delta&sight=shade&appearances=cache&order=runs");
        let mut ws_legacy_bin = open("key=LegacyBin&view=bin&sight=shade");
        let mut ws_modern_bin = open("key=ModernBin&view=bin&sight=shade&sight_turf=1");
        let mut ws_extra = open("key=ExtraIdle&view=delta&sight=shade");
        let mut clients = Vec::new();
        for _ in 0..4 {
            let crate::net::NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else {
                panic!("expected connect");
            };
            clients.push(vm.connect(&login, out));
        }

        let read_json = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
            if let Message::Text(t) = ws.read().unwrap() {
                let v: serde_json::Value = serde_json::from_str(&t).unwrap();
                if v["t"] == "view" || v["t"] == "view_delta" {
                    break v;
                }
            }
        };
        let read_dmrb = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
            if let Message::Binary(b) = ws.read().unwrap() {
                if b.starts_with(b"DMRB") {
                    break b;
                }
            }
        };

        // 5x5 window centered at (3, 3): x in 1..=5, y in 1..=5, row-major index = (y-1)*5 + (x-1).
        // (2, 3) -> idx = 2*5 + 1 = 11 (floor + smoke: opaque=1, turf_opaque=0).
        // (4, 3) -> idx = 2*5 + 3 = 13 (wall turf:     opaque=1, turf_opaque=1).
        // (3, 4) -> idx = 3*5 + 2 = 17 (open floor:    opaque=0, turf_opaque=0).
        const IDX_SMOKE: usize = 11;
        const IDX_WALL: usize = 13;
        const IDX_OPEN: usize = 17;

        vm.send_views();
        let j0 = read_json(&mut ws_json);
        let legacy0 = decode_view_frame(&read_dmrb(&mut ws_legacy_bin)).unwrap();
        let modern0 = decode_view_frame(&read_dmrb(&mut ws_modern_bin)).unwrap();
        let _ = read_json(&mut ws_extra);

        let j0_op_hex = j0["sightOpaque"].as_str().expect("JSON sightOpaque");
        let j0_turf_hex = j0["sightTurfOpaque"].as_str().expect("JSON sightTurfOpaque");
        let j0_op = BitMask::from_hex(j0_op_hex).unwrap().to_bools(25, false);
        let j0_turf = BitMask::from_hex(j0_turf_hex).unwrap().to_bools(25, false);
        assert!(j0_op[IDX_SMOKE] && !j0_turf[IDX_SMOKE], "smoke tile must have sightOpaque=1, sightTurfOpaque=0 (threads={threads})");
        assert!(j0_op[IDX_WALL] && j0_turf[IDX_WALL], "wall tile must have sightOpaque=1, sightTurfOpaque=1 (threads={threads})");
        assert!(!j0_op[IDX_OPEN] && !j0_turf[IDX_OPEN], "open tile must have both 0 (threads={threads})");

        // Legacy v0.1.13 DMRB client MUST NOT receive EXTRA_SIGHT_TURF_OPAQUE.
        assert_eq!(legacy0.extras.sight_opaque.as_ref().map(BitMask::to_hex).as_deref(), Some(j0_op_hex));
        assert_eq!(legacy0.extras.sight_turf_opaque, None, "legacy DMRB client must not receive sight_turf_opaque");

        // Modern DMRB client with sight_turf=1 MUST round-trip sight_turf_opaque identically to JSON.
        assert_eq!(modern0.extras.sight_opaque.as_ref().map(BitMask::to_hex).as_deref(), Some(j0_op_hex));
        assert_eq!(modern0.extras.sight_turf_opaque.as_ref().map(BitMask::to_hex).as_deref(), Some(j0_turf_hex));

        // Now turn (2, 3) from "transparent floor + opaque smoke" into "solid opaque turf wall" (remove smoke).
        // Combined sightOpaque is UNCHANGED, while sightTurfOpaque flips from 0 -> 1 at IDX_SMOKE!
        vm.set_var(&Value::Ref(smoke_turf), "opacity", Value::Num(1.0)).unwrap();
        vm.set_var(&Value::Ref(smoke), "opacity", Value::Num(0.0)).unwrap();
        vm.send_views();

        let j1 = read_json(&mut ws_json);
        let modern1 = decode_view_frame(&read_dmrb(&mut ws_modern_bin)).unwrap();
        let _ = read_json(&mut ws_extra);
        let j1_turf_hex = j1["sightTurfOpaque"].as_str().expect("delta JSON sightTurfOpaque");
        let j1_turf = BitMask::from_hex(j1_turf_hex).unwrap().to_bools(25, false);
        assert!(j1_turf[IDX_SMOKE], "turf wall conversion must flip sightTurfOpaque[IDX_SMOKE] to 1 (threads={threads})");
        assert!(j1_turf[IDX_WALL]);
        assert_eq!(j1["sightOpaque"].as_str(), Some(j0_op_hex));
        assert_eq!(modern1.extras.sight_turf_opaque.as_ref().map(BitMask::to_hex).as_deref(), Some(j1_turf_hex));

        // Under SEE_THRU, sightOpaque and sightTurfOpaque are both omitted.
        for &c in &clients {
            let mob = vm.client_mob(c).unwrap();
            vm.set_var(&Value::Ref(mob), "sight", Value::Num(SEE_THRU as f32)).unwrap();
        }
        vm.send_views();
        let j2 = read_json(&mut ws_json);
        let modern2 = decode_view_frame(&read_dmrb(&mut ws_modern_bin)).unwrap();
        let _ = read_json(&mut ws_extra);
        assert!(j2["sightOpaque"].is_null());
        assert!(j2["sightTurfOpaque"].is_null());
        assert_eq!(modern2.extras.sight_opaque, None);
        assert_eq!(modern2.extras.sight_turf_opaque, None);

        let _ = ws_json.close(None);
        let _ = ws_legacy_bin.close(None);
        let _ = ws_modern_bin.close(None);
        let _ = ws_extra.close(None);
    }
    parallel::set_test_view_threads(None);
}

#[test]
fn shift_screen_loc_handles_all_byond_syntaxes() {
    use rows::shift_screen_loc;

    // Zero delta returns spec verbatim.
    assert_eq!(shift_screen_loc("WEST+1:6,SOUTH:4", 0, 0), "WEST+1:6,SOUTH:4");
    assert_eq!(shift_screen_loc("CENTER", 0, 0), "CENTER");

    // Standard positive & negative pixel shifts.
    assert_eq!(shift_screen_loc("WEST+1:6,SOUTH:4", -16, 8), "WEST+1:-10,SOUTH:12");
    assert_eq!(shift_screen_loc("1,2", 5, -3), "1:5,2:-3");
    assert_eq!(shift_screen_loc("CENTER+-1:16,SOUTH+0:5", -4, 12), "CENTER+-1:12,SOUTH+0:17");
    assert_eq!(shift_screen_loc("WEST+0:6,NORTH+0:--6", -16, 8), "WEST+0:-10,NORTH+0:14");
    assert_eq!(shift_screen_loc("WEST+1:6,SOUTH:4", -6, -4), "WEST+1:0,SOUTH:0");

    // Swapped vertical/horizontal axis keywords.
    assert_eq!(shift_screen_loc("NORTH-1,WEST+1", 10, -4), "NORTH-1:-4,WEST+1:10");
    assert_eq!(shift_screen_loc("SOUTH:6,CENTER-3", 8, -2), "SOUTH:4,CENTER-3:8");
    assert_eq!(shift_screen_loc("TOP-1:2,LEFT+2:4", -6, 10), "TOP-1:12,LEFT+2:-2");
    assert_eq!(shift_screen_loc("1,WEST+2", 7, -5), "1:-5,WEST+2:7");

    // Single-axis CENTER shorthand.
    assert_eq!(shift_screen_loc("CENTER", 12, -8), "CENTER:12,CENTER:-8");
    assert_eq!(shift_screen_loc("CENTER", 0, 16), "CENTER,CENTER:16");
    assert_eq!(shift_screen_loc("CENTER+-1:16", 4, -6), "CENTER+-1:20,CENTER:-6");

    // Inclusive " to " ranges (case-insensitive).
    assert_eq!(
        shift_screen_loc("WEST,SOUTH to EAST,NORTH", 3, -2),
        "WEST:3,SOUTH:-2 to EAST:3,NORTH:-2"
    );
    assert_eq!(
        shift_screen_loc("1:4,2:6 TO 3:8,4:10", -4, 2),
        "1:0,2:8 to 3:4,4:12"
    );

    // Primary and secondary map_id prefixes (distinguished from directional keywords).
    assert_eq!(shift_screen_loc("map:WEST+1:6,SOUTH:4", -16, 8), "map:WEST+1:-10,SOUTH:12");
    assert_eq!(shift_screen_loc("mapwindow.map:CENTER", 5, -5), "mapwindow.map:CENTER:5,CENTER:-5");
    assert_eq!(
        shift_screen_loc("character_preview_[0x2001234]:1,1", 4, 8),
        "character_preview_[0x2001234]:1:4,1:8"
    );

    // Multi-clause semicolon lists.
    assert_eq!(shift_screen_loc("1,1;EAST:2,NORTH:-4", 6, 10), "1:6,1:10;EAST:8,NORTH:6");
    assert_eq!(
        shift_screen_loc("map:1,1;NORTH-1,WEST+1", 4, -3),
        "map:1:4,1:-3;NORTH-1:-3,WEST+1:4"
    );
}

#[test]
fn screen_image_direct_on_client_screen_json_dmrb_and_parallel_parity() {
    use dmrun_protocol::binary_view::{decode_view_frame, AppRef, BinaryApp, BinaryViewStreamDecoder};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{atomic::AtomicU64, Arc};
    use std::time::Duration;
    use tungstenite::Message;

    let _guard = TestThreadsGuard;
    let mut per_thread_wires: Vec<(Vec<String>, Vec<Vec<u8>>)> = Vec::new();
    for threads in [1usize, 2usize] {
        let mut json_wire = Vec::new();
        let mut bin_wire = Vec::new();
        parallel::set_test_view_threads(Some(threads));
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("screen_img_direct.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
/obj/hud_box
    icon = 'hud.dmi'
    icon_state = "slot"
    screen_loc = "WEST+1:6,SOUTH:4"
    plane = 40
    pixel_x = -4
    pixel_y = 2
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let (events, recv) = channel();
        let addr = (0..5)
            .find_map(|_| {
                let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
                crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                    .ok()
                    .map(|_| addr)
            })
            .expect("loopback listener");
        let timeout = Duration::from_secs(4);
        let open = |q: &str| {
            let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
            stream.set_read_timeout(Some(timeout)).unwrap();
            tungstenite::client(format!("ws://{addr}/?{q}"), stream).unwrap().0
        };
        // 4 browser clients so threads=2 exercises parallel Phase 2 encoding.
        let mut ws_json = open("key=JsonHud&view=delta");
        let mut ws_bin = open("key=BinHud&view=bin");
        let mut ws_p3 = open("key=Peer3&view=delta");
        let mut ws_p4 = open("key=Peer4&view=delta");
        let clients = connect_in_order(&mut vm, &recv, timeout, ["JsonHud", "BinHud", "Peer3", "Peer4"]);
        let c_json = clients[0];
        let c_bin = clients[1];

        let hud = vm.instantiate(vm.find_type("/obj/hud_box").unwrap()).unwrap();
        let img_ty = vm.find_type("/image").unwrap();

        // Image A: explicit ABOVE_HUD_PLANE (41), animated pixel_z + alpha.
        let img_a = vm.instantiate(img_ty).unwrap();
        vm.set_var(&Value::Ref(img_a), "icon", Value::cached_resource("progressbar.dmi")).unwrap();
        vm.set_var(&Value::Ref(img_a), "icon_state", Value::str("prog_bar_50")).unwrap();
        vm.set_var(&Value::Ref(img_a), "loc", Value::Ref(hud)).unwrap();
        vm.set_var(&Value::Ref(img_a), "plane", Value::Num(41.0)).unwrap();
        vm.set_var(&Value::Ref(img_a), "pixel_z", Value::Num(0.0)).unwrap();
        vm.set_var(&Value::Ref(img_a), "alpha", Value::Num(0.0)).unwrap();
        let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
        vm.call_global_pub(
            &mut frame,
            "animate",
            vec![
                (None, Value::Ref(img_a)),
                (Some("pixel_z".into()), Value::Num(32.0)),
                (Some("alpha".into()), Value::Num(255.0)),
                (Some("time".into()), Value::Num(5.0)),
            ],
        )
        .unwrap();

        // Image B: FLOAT_PLANE (-32767) -> must inherit hud's plane (40).
        let img_b = vm.instantiate(img_ty).unwrap();
        vm.set_var(&Value::Ref(img_b), "icon", Value::cached_resource("hud.dmi")).unwrap();
        vm.set_var(&Value::Ref(img_b), "icon_state", Value::str("float_badge")).unwrap();
        vm.set_var(&Value::Ref(img_b), "loc", Value::Ref(hud)).unwrap();
        vm.set_var(&Value::Ref(img_b), "plane", Value::Num(-32767.0)).unwrap();

        // Image C: explicit plane = 0 -> must serialize explicit "p":0 (not omitted).
        let img_c = vm.instantiate(img_ty).unwrap();
        vm.set_var(&Value::Ref(img_c), "icon", Value::cached_resource("hud.dmi")).unwrap();
        vm.set_var(&Value::Ref(img_c), "icon_state", Value::str("zero_plane")).unwrap();
        vm.set_var(&Value::Ref(img_c), "loc", Value::Ref(hud)).unwrap();
        vm.set_var(&Value::Ref(img_c), "plane", Value::Num(0.0)).unwrap();

        for c in [c_json, c_bin] {
            vm.set_var(&Value::Ref(c), "screen", Value::list(vec![Value::Ref(hud)])).unwrap();
            vm.set_var(
                &Value::Ref(c),
                "images",
                Value::list(vec![Value::Ref(img_a), Value::Ref(img_b), Value::Ref(img_c)]),
            )
            .unwrap();
        }

        let read_json = |ws: &mut tungstenite::WebSocket<TcpStream>, log: &mut Vec<String>| loop {
            if let Message::Text(t) = ws.read().unwrap() {
                let s = t.to_string();
                let v: serde_json::Value = serde_json::from_str(&s).unwrap();
                if v["t"] == "view" || v["t"] == "view_delta" {
                    log.push(s);
                    break v;
                }
            }
        };
        let read_dmrb = |ws: &mut tungstenite::WebSocket<TcpStream>, log: &mut Vec<Vec<u8>>| loop {
            if let Message::Binary(b) = ws.read().unwrap() {
                if b.starts_with(b"DMRB") {
                    let bytes = b.to_vec();
                    log.push(bytes.clone());
                    break bytes;
                }
            }
        };
        let mut peer_sink = Vec::new();

        let mut bin_state = BinaryViewStreamDecoder::default();
        vm.send_views();
        let j0 = read_json(&mut ws_json, &mut json_wire);
        let b0_pkt = decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap();
        let b0 = bin_state.apply(&b0_pkt).unwrap();
        let _ = read_json(&mut ws_p3, &mut peer_sink);
        let _ = read_json(&mut ws_p4, &mut peer_sink);

        let j_scr = j0["screen"].as_array().unwrap();
        assert_eq!(j_scr.len(), 4, "expected hud + 3 direct screen images (threads={threads}): {j_scr:?}");
        let find_j = |id: ObjId| j_scr.iter().find(|r| r[0] == id.0).expect("missing json screen row");
        let ja = find_j(img_a);
        let jb = find_j(img_b);
        let jc = find_j(img_c);

        // Shifted screen_loc: "WEST+1:6,SOUTH:4" + (-4, +2) -> "WEST+1:2,SOUTH:6".
        assert_eq!(ja[1], "WEST+1:2,SOUTH:6");
        assert_eq!(ja[2], "");
        assert_eq!(ja[3]["p"], 41.0);
        assert_eq!(ja[3]["m"], 0.0);
        assert_eq!(ja[3]["z"], 32.0);
        assert!(ja[3]["an"].is_array(), "animated screen image must preserve `an` track: {ja}");

        assert_eq!(jb[1], "WEST+1:2,SOUTH:6");
        assert_eq!(jb[3]["p"], 40.0, "FLOAT_PLANE screen image must resolve to host plane 40: {jb}");
        assert_eq!(jb[3]["m"], 0.0);

        assert_eq!(jc[1], "WEST+1:2,SOUTH:6");
        assert_eq!(jc[3]["p"], 0.0, "explicit plane=0 screen image must emit explicit p:0: {jc}");
        assert_eq!(jc[3]["m"], 0.0);

        // DMRB binary parity: standard 4-element ScreenRow decoded identically.
        assert_eq!(b0.screen.len(), 4);
        let find_b = |id: ObjId| b0.screen.iter().find(|r| r.id == id.0).expect("missing dmrb screen row");
        let ba = find_b(img_a);
        let bb = find_b(img_b);
        let bc = find_b(img_c);
        assert_eq!(ba.screen_loc, "WEST+1:2,SOUTH:6");
        assert_eq!(ba.name, "");
        assert_eq!(ba.app.plane, Some(41.0));
        assert_eq!(ba.app.mouse_opacity, Some(0.0));
        assert_eq!(ba.app.pixel_z, Some(32.0));
        assert!(ba.app.anim_tracks_json.is_some());
        assert_eq!(bb.app.plane, Some(40.0));
        assert_eq!(bb.app.mouse_opacity, Some(0.0));
        assert_eq!(bc.app.plane, Some(0.0));
        assert_eq!(bc.app.mouse_opacity, Some(0.0));

        // Ensure raw packet AppRef for screen rows is cleanly valid (no empty fallback).
        for row in &b0_pkt.screen {
            if let AppRef::Inline(app) = &row.app {
                assert_ne!(**app, BinaryApp::default());
            }
        }

        // Changing host's plane from 40 -> 42 must invalidate img_b's cached appearance & update p:42!
        vm.set_var(&Value::Ref(hud), "plane", Value::Num(42.0)).unwrap();
        vm.send_views();
        let j1 = read_json(&mut ws_json, &mut json_wire);
        let b1_pkt = decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap();
        let b1 = bin_state.apply(&b1_pkt).unwrap();
        let jb1 = j1["screen"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[0] == img_b.0)
            .expect("img_b delta row after host plane change");
        assert_eq!(jb1[3]["p"], 42.0, "FLOAT_PLANE screen image must update when host plane changes");
        let bb1 = b1.screen.iter().find(|r| r.id == img_b.0).unwrap();
        assert_eq!(bb1.app.plane, Some(42.0));

        // Stationary tick must emit zero frames for both JSON and DMRB!
        vm.send_views();
        ws_json.get_mut().set_read_timeout(Some(Duration::from_millis(80))).unwrap();
        ws_bin.get_mut().set_read_timeout(Some(Duration::from_millis(80))).unwrap();
        assert!(ws_json.read().is_err(), "stationary tick with screen images must emit 0 JSON frames");
        assert!(ws_bin.read().is_err(), "stationary tick with screen images must emit 0 DMRB frames");

        // Direct-host override = 1 must hide `hud` from `screen` and resolve clicks on `img_a` to `hud`.
        ws_json.get_mut().set_read_timeout(Some(timeout)).unwrap();
        ws_bin.get_mut().set_read_timeout(Some(timeout)).unwrap();
        vm.set_var(&Value::Ref(img_a), "override", Value::Num(1.0)).unwrap();
        vm.send_views();
        let j2 = read_json(&mut ws_json, &mut json_wire);
        let b2 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        assert_eq!(j2["screen_order"], serde_json::json!([img_a.0, img_b.0, img_c.0]));
        assert!(!b2.screen.iter().any(|r| r.id == hud.0), "override=1 on direct screen root must hide host");
        let m_json = vm.client_mob(c_json).unwrap();
        assert!(matches!(
            vm.mouse_target(c_json, m_json, img_a),
            Some((Value::Ref(target), Value::Null)) if target == hud
        ));

        let _ = ws_json.close(None);
        let _ = ws_bin.close(None);
        let _ = ws_p3.close(None);
        let _ = ws_p4.close(None);
        per_thread_wires.push((json_wire, bin_wire));
    }
    assert_eq!(
        per_thread_wires[0], per_thread_wires[1],
        "single-thread and parallel wire streams must be byte-for-byte identical for direct screen images"
    );
}

#[test]
fn screen_image_on_vis_contents_inventory_item_repro_204a_204b() {
    use dmrun_protocol::binary_view::{decode_view_frame, BinaryViewStreamDecoder};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{atomic::AtomicU64, Arc};
    use std::time::Duration;
    use tungstenite::Message;

    let _guard = TestThreadsGuard;
    let mut per_thread_wires: Vec<(Vec<String>, Vec<Vec<u8>>)> = Vec::new();
    for threads in [1usize, 2usize] {
        let mut json_wire = Vec::new();
        let mut bin_wire = Vec::new();
        parallel::set_test_view_threads(Some(threads));
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("repro_204.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
/obj/slot
    icon = 'hud.dmi'
    icon_state = "inv_slot"
    screen_loc = "WEST+1:6,SOUTH:4"
    plane = 40
    pixel_x = 2
    pixel_y = -2
/obj/item/tank
    icon = 'tank.dmi'
    icon_state = "oxygen"
    plane = 41
    pixel_x = -4
    pixel_y = 6
/obj/radial_btn
    icon = 'hud.dmi'
    icon_state = "btn"
    mouse_opacity = 1
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let (events, recv) = channel();
        let addr = (0..5)
            .find_map(|_| {
                let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
                crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                    .ok()
                    .map(|_| addr)
            })
            .expect("loopback listener");
        let timeout = Duration::from_secs(4);
        let open = |q: &str| {
            let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
            stream.set_read_timeout(Some(timeout)).unwrap();
            tungstenite::client(format!("ws://{addr}/?{q}"), stream).unwrap().0
        };
        let mut ws_json = open("key=TankJson&view=delta");
        let mut ws_bin = open("key=TankBin&view=bin");
        let mut ws_p3 = open("key=Peer3&view=delta");
        let mut ws_p4 = open("key=Peer4&view=delta");
        let clients = connect_in_order(&mut vm, &recv, timeout, ["TankJson", "TankBin", "Peer3", "Peer4"]);
        let c_json = clients[0];
        let c_bin = clients[1];
        let m_json = vm.client_mob(c_json).unwrap();

        // Exact #204-A / #204-B setup:
        // - `tank.loc == mob` (NOT on a turf — held/worn item in inventory!)
        // - `slot` is in `client.screen`, and `tank` is inside `slot.vis_contents`
        // - `bar` is a `/datum/progressbar`-style `/image` in `client.images` with `bar.loc = tank`
        let slot = vm.instantiate(vm.find_type("/obj/slot").unwrap()).unwrap();
        let tank = vm.instantiate(vm.find_type("/obj/item/tank").unwrap()).unwrap();
        vm.relocate(tank, Some(m_json));
        vm.set_var(&Value::Ref(slot), "vis_contents", Value::list(vec![Value::Ref(tank)])).unwrap();

        for c in [c_json, c_bin] {
            vm.set_var(&Value::Ref(c), "screen", Value::list(vec![Value::Ref(slot)])).unwrap();
        }

        let read_json = |ws: &mut tungstenite::WebSocket<TcpStream>, log: &mut Vec<String>| loop {
            if let Message::Text(t) = ws.read().unwrap() {
                let s = t.to_string();
                let v: serde_json::Value = serde_json::from_str(&s).unwrap();
                if v["t"] == "view" || v["t"] == "view_delta" {
                    log.push(s);
                    break v;
                }
            }
        };
        let read_dmrb = |ws: &mut tungstenite::WebSocket<TcpStream>, log: &mut Vec<Vec<u8>>| loop {
            if let Message::Binary(b) = ws.read().unwrap() {
                if b.starts_with(b"DMRB") {
                    let bytes = b.to_vec();
                    log.push(bytes.clone());
                    break bytes;
                }
            }
        };
        let mut peer_sink = Vec::new();

        // Tick 0: warm `snap.screen_fast` with ONLY `slot` (no screen images yet!).
        let mut bin_state = BinaryViewStreamDecoder::default();
        vm.send_views();
        let j0 = read_json(&mut ws_json, &mut json_wire);
        let b0 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        let _ = read_json(&mut ws_p3, &mut peer_sink);
        let _ = read_json(&mut ws_p4, &mut peer_sink);
        assert_eq!(j0["screen"].as_array().unwrap().len(), 1);
        assert_eq!(b0.screen.len(), 1);

        // Tick 1: attach progressbar `bar` to `tank` WITHOUT modifying `client.screen`!
        // Must bypass `fast_screen_same` and immediately emit `bar` in `screen`.
        let bar = vm.instantiate(vm.find_type("/image").unwrap()).unwrap();
        vm.set_var(&Value::Ref(bar), "icon", Value::cached_resource("progressbar.dmi")).unwrap();
        vm.set_var(&Value::Ref(bar), "icon_state", Value::str("prog_bar_100")).unwrap();
        vm.set_var(&Value::Ref(bar), "loc", Value::Ref(tank)).unwrap();
        vm.set_var(&Value::Ref(bar), "plane", Value::Num(41.0)).unwrap();
        vm.set_var(&Value::Ref(bar), "appearance_flags", Value::Num(4.0)).unwrap();
        vm.set_var(&Value::Ref(bar), "pixel_z", Value::Num(0.0)).unwrap();
        vm.set_var(&Value::Ref(bar), "alpha", Value::Num(0.0)).unwrap();
        let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
        vm.call_global_pub(
            &mut frame,
            "animate",
            vec![
                (None, Value::Ref(bar)),
                (Some("pixel_z".into()), Value::Num(32.0)),
                (Some("alpha".into()), Value::Num(255.0)),
                (Some("time".into()), Value::Num(5.0)),
            ],
        )
        .unwrap();
        for c in [c_json, c_bin] {
            vm.set_var(&Value::Ref(c), "images", Value::list(vec![Value::Ref(bar)])).unwrap();
        }

        vm.send_views();
        let j1 = read_json(&mut ws_json, &mut json_wire);
        let b1 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();

        // Must NOT be in atoms; MUST be in screen with accumulated offset:
        // slot (+2, -2) + tank (-4, +6) = (-2, +4) -> "WEST+1:6,SOUTH:4" -> "WEST+1:4,SOUTH:8".
        assert!(
            !j1["atoms"].as_array().unwrap().iter().any(|r| r[0] == bar.0),
            "HUD-anchored progressbar must not be emitted in world atoms"
        );
        let jbar = j1["screen"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[0] == bar.0)
            .expect("progressbar on vis_contents inventory item must be emitted in screen");
        assert_eq!(jbar[1], "WEST+1:4,SOUTH:8");
        assert_eq!(jbar[2], "");
        assert_eq!(jbar[3]["s"], "prog_bar_100");
        assert_eq!(jbar[3]["p"], 41.0);
        assert_eq!(jbar[3]["m"], 0.0, "non-override progressbar must have m:0 so clicks pass through to tank");
        assert_eq!(jbar[3]["z"], 32.0);
        assert!(jbar[3]["an"].is_array(), "progressbar animation track must be preserved");

        let bbar = b1.screen.iter().find(|r| r.id == bar.0).expect("DMRB progressbar screen row");
        assert_eq!(bbar.screen_loc, "WEST+1:4,SOUTH:8");
        assert_eq!(bbar.app.icon_state.as_deref(), Some("prog_bar_100"));
        assert_eq!(bbar.app.plane, Some(41.0));
        assert_eq!(bbar.app.mouse_opacity, Some(0.0));
        assert!(bbar.app.anim_tracks_json.is_some());

        // Non-override bar itself must NOT be accepted as a click target, while a clickable
        // vis_contents child attached to `bar` IS accepted with loc = Null (HUD).
        assert!(vm.mouse_target(c_json, m_json, bar).is_none());
        let radial_btn = vm.instantiate(vm.find_type("/obj/radial_btn").unwrap()).unwrap();
        vm.set_var(&Value::Ref(bar), "vis_contents", Value::list(vec![Value::Ref(radial_btn)])).unwrap();
        assert!(matches!(
            vm.mouse_target(c_json, m_json, radial_btn),
            Some((Value::Ref(target), Value::Null)) if target == radial_btn
        ));
        vm.set_var(&Value::Ref(bar), "vis_contents", Value::list(vec![])).unwrap();

        // Tick 2: mutate `bar.icon_state` ONLY (neither `client.screen` nor `slot` changed!).
        // Must bypass `fast_screen_same` and emit updated `bar` row.
        vm.set_var(&Value::Ref(bar), "icon_state", Value::str("prog_bar_65")).unwrap();
        vm.send_views();
        let j2 = read_json(&mut ws_json, &mut json_wire);
        let b2 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        let jbar2 = j2["screen"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[0] == bar.0)
            .expect("updated bar row on icon_state change");
        assert_eq!(jbar2[3]["s"], "prog_bar_65");
        assert_eq!(b2.screen.iter().find(|r| r.id == bar.0).unwrap().app.icon_state.as_deref(), Some("prog_bar_65"));

        // Tick 3: mutate `slot.screen_loc` -> `bar`'s shifted screen_loc must update too!
        vm.set_var(&Value::Ref(slot), "screen_loc", Value::str("EAST-1:10,SOUTH+1:2")).unwrap();
        vm.send_views();
        let j3 = read_json(&mut ws_json, &mut json_wire);
        let b3 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        let jbar3 = j3["screen"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[0] == bar.0)
            .expect("updated bar row on slot.screen_loc change");
        assert_eq!(jbar3[1], "EAST-1:8,SOUTH+1:6");
        assert_eq!(b3.screen.iter().find(|r| r.id == bar.0).unwrap().screen_loc, "EAST-1:8,SOUTH+1:6");

        // Tick 4: set `bar.override = 1` -> must exclude `tank` from `slot`'s vis_contents,
        // keep `bar` clickable (no forced m:0), and resolve clicks on `bar` to `tank`!
        vm.set_var(&Value::Ref(bar), "override", Value::Num(1.0)).unwrap();
        vm.send_views();
        let j4 = read_json(&mut ws_json, &mut json_wire);
        let b4 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        let jslot4 = j4["screen"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[0] == slot.0)
            .expect("slot row rebuilt without overridden tank");
        let slot_has_tank = jslot4[3]["o"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|child| child.get("vi") == Some(&serde_json::json!(tank.0))));
        assert!(!slot_has_tank, "override=1 screen image must hide tank in slot's vis_contents: {jslot4}");
        let jbar4 = j4["screen"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[0] == bar.0)
            .expect("override bar row");
        assert!(jbar4[3].get("m").is_none(), "override=1 bar must keep default clickable mouse_opacity: {jbar4}");
        assert_eq!(b4.screen.iter().find(|r| r.id == bar.0).unwrap().app.mouse_opacity, None);
        assert!(matches!(
            vm.mouse_target(c_json, m_json, bar),
            Some((Value::Ref(target), Value::Null)) if target == tank
        ));

        // Tick 5: remove `bar` from `client.images` -> must remove `bar` from screen and restore `tank` in `slot`!
        for c in [c_json, c_bin] {
            vm.set_var(&Value::Ref(c), "images", Value::list(vec![])).unwrap();
        }
        vm.send_views();
        let j5 = read_json(&mut ws_json, &mut json_wire);
        let b5 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        assert_eq!(j5["screen_order"], serde_json::json!([slot.0]));
        assert_eq!(b5.screen.len(), 1);
        assert_eq!(b5.screen[0].id, slot.0);
        let jslot5 = j5["screen"].as_array().unwrap().iter().find(|r| r[0] == slot.0).unwrap();
        assert!(
            jslot5[3]["o"]
                .as_array()
                .is_some_and(|arr| arr.iter().any(|child| child.get("vi") == Some(&serde_json::json!(tank.0)))),
            "removing override image must restore tank in slot's vis_contents"
        );

        // Tick 6: re-add `bar` (non-override), then remove `tank` from `slot.vis_contents` -> `bar` must disappear!
        vm.set_var(&Value::Ref(bar), "override", Value::Num(0.0)).unwrap();
        for c in [c_json, c_bin] {
            vm.set_var(&Value::Ref(c), "images", Value::list(vec![Value::Ref(bar)])).unwrap();
        }
        vm.send_views();
        let j6 = read_json(&mut ws_json, &mut json_wire);
        let b6 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        assert_eq!(j6["screen_order"], serde_json::json!([slot.0, bar.0]));
        assert_eq!(b6.screen.len(), 2);

        vm.set_var(&Value::Ref(slot), "vis_contents", Value::list(vec![])).unwrap();
        vm.send_views();
        let j7 = read_json(&mut ws_json, &mut json_wire);
        let b7 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        assert_eq!(j7["screen_order"], serde_json::json!([slot.0]));
        assert_eq!(b7.screen.len(), 1);
        assert_eq!(b7.screen[0].id, slot.0);

        // Tick 8: FLOAT_PLANE image on vis_contents item respects tank.plane (41) and VIS_INHERIT_PLANE (slot.plane = 40),
        // AND dropping tank onto a turf transitions `bar` seamlessly from `screen` -> `atoms` and back!
        vm.set_var(&Value::Ref(bar), "plane", Value::Num(-32767.0)).unwrap();
        vm.set_var(&Value::Ref(slot), "vis_contents", Value::list(vec![Value::Ref(tank)])).unwrap();
        vm.send_views();
        let j8 = read_json(&mut ws_json, &mut json_wire);
        let b8 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        assert_eq!(
            j8["screen"].as_array().unwrap().iter().find(|r| r[0] == bar.0).unwrap()[3]["p"],
            41.0,
            "FLOAT_PLANE on vis_contents item uses item's own plane (41)"
        );
        assert_eq!(b8.screen.iter().find(|r| r.id == bar.0).unwrap().app.plane, Some(41.0));

        // Setting VIS_INHERIT_PLANE (16) on `tank` makes `bar` inherit `slot.plane` (40).
        vm.set_var(&Value::Ref(tank), "vis_flags", Value::Num(16.0)).unwrap();
        vm.send_views();
        let j9 = read_json(&mut ws_json, &mut json_wire);
        let b9 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        assert_eq!(
            j9["screen"].as_array().unwrap().iter().find(|r| r[0] == bar.0).unwrap()[3]["p"],
            40.0,
            "FLOAT_PLANE on VIS_INHERIT_PLANE vis_contents item inherits host slot plane (40)"
        );
        assert_eq!(b9.screen.iter().find(|r| r.id == bar.0).unwrap().app.plane, Some(40.0));

        // Drop tank onto floor turf -> bar moves from `screen` to world `atoms`.
        let floor = *vm.grid.get(&(3, 3, 1)).unwrap();
        vm.set_var(&Value::Ref(slot), "vis_contents", Value::list(vec![])).unwrap();
        vm.relocate(tank, Some(floor));
        vm.send_views();
        let j10 = read_json(&mut ws_json, &mut json_wire);
        let b10 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        assert_eq!(j10["screen_order"], serde_json::json!([slot.0]));
        assert!(j10["atoms"].as_array().unwrap().iter().any(|r| r[0] == bar.0));
        assert!(!b10.screen.iter().any(|r| r.id == bar.0));
        assert!(b10.atoms.iter().any(|r| r.id == bar.0));

        // Pick tank back up into slot.vis_contents -> bar moves back from `atoms` to `screen`!
        vm.relocate(tank, Some(m_json));
        vm.set_var(&Value::Ref(slot), "vis_contents", Value::list(vec![Value::Ref(tank)])).unwrap();
        vm.send_views();
        let j11 = read_json(&mut ws_json, &mut json_wire);
        let b11 = bin_state.apply(&decode_view_frame(&read_dmrb(&mut ws_bin, &mut bin_wire)).unwrap()).unwrap();
        assert_eq!(j11["screen_order"], serde_json::json!([slot.0, bar.0]));
        assert!(!b11.atoms.iter().any(|r| r.id == bar.0));
        assert!(b11.screen.iter().any(|r| r.id == bar.0));

        let _ = ws_json.close(None);
        let _ = ws_bin.close(None);
        let _ = ws_p3.close(None);
        let _ = ws_p4.close(None);
        per_thread_wires.push((json_wire, bin_wire));
    }
    assert_eq!(
        per_thread_wires[0], per_thread_wires[1],
        "single-thread and parallel wire streams must be byte-for-byte identical for vis_contents screen images"
    );
}

#[test]
fn stagger_initial_binary_views_for_two_hundred_joiners() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("join.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 32
    maxy = 32
    maxz = 1
    view = 2
/mob/Login()
    ..()
    loc = locate(rand(1,32), rand(1,32), 1)
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    for i in 0..200 {
        let login = crate::net::Login {
            key: format!("Join{i}"),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: true,
        };
        vm.connect(&login, crate::net::WsOut::test_browser());
    }
    assert_eq!(vm.clients.len(), 200);
    for pass in 1..=9 {
        vm.tick_count += 1;
        vm.send_views();
        let sent = vm.clients.values().filter(|c| c.out.pending_views() > 0).count();
        assert_eq!(sent, (pass * 24).min(200));
    }
}

#[test]
fn ext2_sight_solid_opaque_excludes_opaque_movables_and_always_emits_wt() {
    use dmrun_protocol::binary_view::{decode_view_frame, BitMask};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{atomic::AtomicU64, Arc};
    use std::time::Duration;
    use tungstenite::Message;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("ext2_solid_opaque.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 9
    maxy = 9
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
    opacity = 0
/obj/resin_wall
    icon = 'resin.dmi'
    opacity = 1
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#,
    )
    .unwrap();

    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    vm.time = 12.5;
    assert!(vm.ext.animations.is_empty());

    // Solid opaque wall turf at (4, 3, 1); opaque movable resin wall on transparent turf at (2, 3, 1).
    let wall_turf = *vm.grid.get(&(4, 3, 1)).unwrap();
    vm.set_var(&Value::Ref(wall_turf), "opacity", Value::Num(1.0)).unwrap();
    let resin_turf = *vm.grid.get(&(2, 3, 1)).unwrap();
    let resin = vm.instantiate(vm.find_type("/obj/resin_wall").unwrap()).unwrap();
    vm.relocate(resin, Some(resin_turf));

    let (events, recv) = channel();
    let addr = (0..5)
        .find_map(|_| {
            let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                .ok()
                .map(|_| addr)
        })
        .expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let open = |q: &str| {
        let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        tungstenite::client(format!("ws://{addr}/?{q}"), stream).unwrap().0
    };
    let mut ws_json = open("key=Ext2Json&view=delta&sight=shade&sight_turf=1&ext2=1");
    let mut ws_bin = open("key=Ext2Bin&view=bin&sight=shade&sight_turf=1&ext2=1");
    for _ in 0..2 {
        let crate::net::NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else {
            panic!("expected connect");
        };
        vm.connect(&login, out);
    }

    vm.send_views();
    let j0 = loop {
        if let Message::Text(t) = ws_json.read().unwrap() {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["t"] == "view" || v["t"] == "view_delta" {
                break v;
            }
        }
    };
    let b0 = loop {
        if let Message::Binary(b) = ws_bin.read().unwrap() {
            if b.starts_with(b"DMRB") {
                break decode_view_frame(&b).unwrap();
            }
        }
    };

    // 5x5 window centered at (3, 3): (2,3) -> idx 11 (resin movable), (4,3) -> idx 13 (wall turf), (3,4) -> idx 17 (open).
    const IDX_RESIN: usize = 11;
    const IDX_WALL: usize = 13;
    const IDX_OPEN: usize = 17;

    let j_solid_hex = j0["sightSolidOpaque"].as_str().expect("JSON ext2 sightSolidOpaque");
    let j_solid = BitMask::from_hex(j_solid_hex).unwrap().to_bools(25, false);
    assert!(!j_solid[IDX_RESIN], "opaque movable (alien resin/airlock) must NOT set sightSolidOpaque");
    assert!(j_solid[IDX_WALL], "solid wall turf must set sightSolidOpaque");
    assert!(!j_solid[IDX_OPEN], "open floor must not set sightSolidOpaque");
    assert_eq!(j0["wt"].as_f64(), Some(12.5), "JSON view must always include wt even without animations");

    let b_solid = b0.extras.sight_solid_opaque.as_ref().expect("DMRB ext2 sight_solid_opaque").to_bools(25, false);
    assert_eq!(b_solid, j_solid, "DMRB sight_solid_opaque must match JSON");
    assert_eq!(b0.header.world_time, Some(12.5), "DMRB view must always include wt even without animations");

    let _ = ws_json.close(None);
    let _ = ws_bin.close(None);
}

#[test]
fn nested_carrier_eye_inherits_turf_carrier_step_and_step_frac() {
    use dmrun_protocol::binary_view::decode_view_frame;
    use std::net::{TcpListener, TcpStream};
    use std::sync::{atomic::AtomicU64, Arc};
    use std::time::Duration;
    use tungstenite::Message;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("nested_eye_step.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/obj/bodybag
/obj/crate
/mob/carrier
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"#,
    )
    .unwrap();

    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let (events, recv) = channel();
    let addr = (0..5)
        .find_map(|_| {
            let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                .ok()
                .map(|_| addr)
        })
        .expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    let mut ws = tungstenite::client(format!("ws://{addr}/?key=Nested&view=bin&ext2=1"), stream)
        .unwrap()
        .0;
    let crate::net::NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else {
        panic!("expected connect");
    };
    let client = vm.connect(&login, out);
    let player = vm.client_mob(client).unwrap();

    // Nest player -> bodybag -> crate -> carrier -> turf(3, 3, 1) with fractional step_x/step_y on carrier.
    let turf = *vm.grid.get(&(3, 3, 1)).unwrap();
    let carrier = vm.instantiate(vm.find_type("/mob/carrier").unwrap()).unwrap();
    let crate_obj = vm.instantiate(vm.find_type("/obj/crate").unwrap()).unwrap();
    let bodybag = vm.instantiate(vm.find_type("/obj/bodybag").unwrap()).unwrap();
    vm.relocate(carrier, Some(turf));
    vm.relocate(crate_obj, Some(carrier));
    vm.relocate(bodybag, Some(crate_obj));
    vm.relocate(player, Some(bodybag));
    vm.set_var(&Value::Ref(carrier), "step_x", Value::Num(12.25)).unwrap();
    vm.set_var(&Value::Ref(carrier), "step_y", Value::Num(4.5)).unwrap();

    assert_eq!(vm.eye_step(player), [12, 4]);

    vm.send_views();
    let frame = loop {
        if let Message::Binary(b) = ws.read().unwrap() {
            if b.starts_with(b"DMRB") {
                break decode_view_frame(&b).unwrap();
            }
        }
    };
    assert_eq!(frame.extras.eye_step, Some([12, 4]));
    assert_eq!(frame.extras.eye_step_frac, Some([196, 72]));
    let _ = ws.close(None);
}

#[test]
fn projected_turf_movables_inherit_the_visual_holders_plane_when_requested() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("vis_turf_plane.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 2
    maxy = 1
    maxz = 2
/obj/marker
    icon = 'item.dmi'
    plane = 3
/world/New()
    ..()
    for(var/x in 1 to 2)
        var/turf/top = locate(x, 1, 2)
        top.plane = 1
        var/turf/below = locate(x, 1, 1)
        below.plane = 4
        if(x == 2)
            below.vis_flags = VIS_INHERIT_PLANE
        top.vis_contents += below
        var/obj/marker/normal = new(below)
        normal.icon_state = "normal"
        var/obj/marker/projected = new(below)
        projected.icon_state = "projected"
        projected.vis_flags = VIS_INHERIT_PLANE
        var/obj/marker/nested = new
        nested.icon_state = "nested"
        nested.vis_flags = VIS_INHERIT_PLANE
        projected.vis_contents += nested
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    for x in 1..=2 {
        let top = *vm.grid.get(&(x, 1, 2)).unwrap();
        let app = vm.appearance_json(&Value::Ref(top), None, 0).unwrap();
        let children = app["o"].as_array().unwrap();
        let marker = |name: &str| children.iter().find(|a| a["s"] == name).unwrap();
        assert_eq!(marker("normal")["p"], 3.0);
        assert_eq!(marker("projected")["p"], 1.0);
        assert_eq!(marker("projected")["o"][0]["p"], 1.0);
    }
}

#[test]
fn vis_contents_turf_respects_each_viewers_see_invisible() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("vis_turf.dme");
    std::fs::write(&dme, r#"
/world
    maxx = 16
    maxy = 16
    maxz = 2
    view = 7
/obj/marker
    icon = 'item.dmi'
/mob/Login()
    ..()
    loc = locate(8, 8, 2)
    var/obj/camera = new
    camera.screen_loc = "1,1"
    camera.vis_contents += locate(9, 8, 1)
    client.screen += camera
/world/New()
    ..()
    var/turf/top = locate(9, 8, 2)
    var/turf/below = locate(9, 8, 1)
    top.vis_contents += below
    for(var/level in list(0, 20, 60, 100, 101))
        var/obj/marker/M = new(below)
        M.invisibility = level
        M.icon_state = "level[level]"
    var/obj/marker/hidden = new(below)
    hidden.icon_state = "hidden"
    hidden.vis_flags = VIS_HIDE
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let mut peers = [join(&mut vm, "A", false), join(&mut vm, "B", true)];
    let top = *vm.grid.get(&(9, 8, 2)).unwrap();
    // Swap the two viewers' thresholds without changing the turf or any child.
    // Exercise both the full and delta wires, including steady-state cache hits.
    for levels in [[0, 25], [25, 0], [20, 60], [101, 100], [0, 0]] {
        for (peer, level) in peers.iter().zip(levels) {
            let mob = vm.client_mob(peer.id).unwrap();
            vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(level as f32)).unwrap();
        }
        check(&mut vm, &mut peers);
        check(&mut vm, &mut peers);
        for (peer, level) in peers.iter().zip(levels) {
            let frame = peer.previous.as_ref().unwrap();
            let (_, row) = frame.atoms.iter().find(|(id, _)| *id == top).unwrap();
            for contents in [row, &frame.screen[0].1] {
                for inv in [0, 20, 60, 100, 101] {
                    let visible = contents.contains(&format!("\"level{inv}\""));
                    assert_eq!(visible, inv <= level && inv < 101, "see={level}, row={contents}");
                }
                assert!(!contents.contains("\"hidden\""));
            }
        }
    }
}


#[test]
fn openspace_vis_contents_turf_uses_flat_chunk_cache_and_invalidates_on_below_changes() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("openspace_cache.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 20
    maxy = 20
    maxz = 2
    view = 7
/turf/floor
    icon = 'floor.dmi'
    icon_state = "steel"
/turf/openspace
    icon = 'space.dmi'
    icon_state = "open"
/obj/crate
    icon = 'crate.dmi'
    icon_state = "closed"
/obj/ghost_marker
    icon = 'crate.dmi'
    icon_state = "hidden"
    invisibility = 60
/mob/Login()
    ..()
    loc = locate(10, 10, 2)
/world/New()
    ..()
    for(var/x in 1 to 20)
        for(var/y in 1 to 20)
            var/turf/below = new /turf/floor(locate(x, y, 1))
            var/turf/above = new /turf/openspace(locate(x, y, 2))
            above.vis_contents += below
    new /obj/crate(locate(11, 10, 1))
    new /obj/ghost_marker(locate(12, 10, 1))
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let mut peers = vec![join(&mut vm, "A", false), join(&mut vm, "B", true)];

    // Pass 1: warm chunk fanout cache across all ~225 openspace tiles on Z2.
    check(&mut vm, &mut peers);
    let stats_after_warm = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert!(stats_after_warm.rebuilds > 0);

    // Pass 2: steady state — every openspace chunk must hit cross-pass flat revalidation with 0 rebuilds!
    check(&mut vm, &mut peers);
    let stats_steady = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert_eq!(
        stats_steady.rebuilds, stats_after_warm.rebuilds,
        "steady-state openspace chunks must revalidate flat without rebuilding"
    );
    assert!(
        stats_steady.cross_pass_revalidations > stats_after_warm.cross_pass_revalidations,
        "openspace chunks must record cross-pass flat revalidation hits"
    );

    // Pass 3: mutate `below_turf`'s own icon_state on Z1 -> Z2 openspace tile must invalidate & match oracle.
    let below_10_10 = *vm.grid.get(&(10, 10, 1)).unwrap();
    vm.set_var(&Value::Ref(below_10_10), "icon_state", Value::str("damaged")).unwrap();
    check(&mut vm, &mut peers);

    // Pass 4: mutate movable appearance on `below_turf` (crate on Z1) -> Z2 openspace must invalidate.
    let below_11_10 = *vm.grid.get(&(11, 10, 1)).unwrap();
    let crate_id = vm.obj(below_11_10).unwrap().contents.iter().next().unwrap();
    vm.set_var(&Value::Ref(crate_id), "icon_state", Value::str("open")).unwrap();
    check(&mut vm, &mut peers);

    // Pass 5: move crate from (11,10,1) to (11,11,1) -> both Z2 openspace tiles must update, others surgically reuse.
    let before_surgical = vm.caches.view_pass.as_ref().unwrap().chunks.stats.surgical_tile_reuses;
    let below_11_11 = *vm.grid.get(&(11, 11, 1)).unwrap();
    vm.relocate(crate_id, Some(below_11_11));
    check(&mut vm, &mut peers);
    assert!(
        vm.caches.view_pass.as_ref().unwrap().chunks.stats.surgical_tile_reuses > before_surgical,
        "moving one movable on Z1 must surgically reuse untouched openspace tiles on Z2"
    );

    // Pass 6: previously invisible movable on Z1 becomes visible (invisibility -> 0) -> Z2 openspace must show it.
    let below_12_10 = *vm.grid.get(&(12, 10, 1)).unwrap();
    let marker_id = vm.obj(below_12_10).unwrap().contents.iter().next().unwrap();
    vm.set_var(&Value::Ref(marker_id), "invisibility", Value::Num(0.0)).unwrap();
    check(&mut vm, &mut peers);

    // Pass 7: steady state again -> 0 rebuilds.
    let before_final = vm.caches.view_pass.as_ref().unwrap().chunks.stats.rebuilds;
    check(&mut vm, &mut peers);
    assert_eq!(vm.caches.view_pass.as_ref().unwrap().chunks.stats.rebuilds, before_final);
}

#[test]
fn client_images_alpha_inheritance_visible_invisible_vis_contents_and_screen() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("stealth_hud_alpha.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 7
    maxy = 7
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
    icon_state = "floor"
/mob/target
    icon = 'human.dmi'
    icon_state = "human"
    alpha = 255
/mob/invis_target
    icon = 'human.dmi'
    icon_state = "ghost"
    invisibility = 60
    alpha = 50
/obj/vis_host
    icon = 'host.dmi'
    icon_state = "host"
    alpha = 200
/obj/vis_child
    icon = 'child.dmi'
    icon_state = "child"
    alpha = 100
/obj/vis_child_reset
    icon = 'child.dmi'
    icon_state = "reset"
    alpha = 128
    appearance_flags = 4
/obj/hud_box
    icon = 'hud.dmi'
    icon_state = "slot"
    screen_loc = "WEST+1,SOUTH+1"
    plane = 40
    alpha = 80
/mob/viewer
    icon = 'human.dmi'
    icon_state = "sec"
    see_invisible = 25
/world/New()
    ..()
    var/mob/target/T = new(locate(4, 4, 1))
    T.tag = "target"
    var/mob/invis_target/IT = new(locate(5, 4, 1))
    IT.tag = "invis_target"
    var/obj/vis_host/VH = new(locate(4, 5, 1))
    VH.tag = "vis_host"
    var/obj/vis_child/VC = new()
    VC.tag = "vis_child"
    VH.vis_contents += VC
    var/obj/vis_child_reset/VCR = new()
    VCR.tag = "vis_child_reset"
    VH.vis_contents += VCR
/client/New()
    mob = new /mob/viewer(locate(4, 4, 1))
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let target = vm.tags["target"];
    let invis_target = vm.tags["invis_target"];
    let vis_child = vm.tags["vis_child"];
    let vis_child_reset = vm.tags["vis_child_reset"];

    let peer = join(&mut vm, "SecOfficer", false);
    let client = peer.id;
    let img_ty = vm.find_type("/image").unwrap();
    let hud_box = vm.instantiate(vm.find_type("/obj/hud_box").unwrap()).unwrap();
    vm.set_var(&Value::Ref(client), "screen", Value::list(vec![Value::Ref(hud_box)])).unwrap();

    let make_img = |vm: &mut Vm, loc: ObjId, state: &str, flags: f32, is_override: bool, alpha: f32| -> ObjId {
        let id = vm.instantiate(img_ty).unwrap();
        vm.set_var(&Value::Ref(id), "icon", Value::cached_resource("hud.dmi")).unwrap();
        vm.set_var(&Value::Ref(id), "icon_state", Value::str(state)).unwrap();
        vm.set_var(&Value::Ref(id), "loc", Value::Ref(loc)).unwrap();
        if flags != 0.0 {
            vm.set_var(&Value::Ref(id), "appearance_flags", Value::Num(flags)).unwrap();
        }
        if is_override {
            vm.set_var(&Value::Ref(id), "override", Value::Num(1.0)).unwrap();
        }
        if alpha < 255.0 {
            vm.set_var(&Value::Ref(id), "alpha", Value::Num(alpha)).unwrap();
        }
        id
    };

    // 1. Visible stealthed target: SecHUD image (RESET_COLOR | PIXEL_SCALE | KEEP_APART = 82, no RESET_ALPHA).
    let img_sechud = make_img(&mut vm, target, "hudsec", 2.0 + 16.0 + 64.0, false, 255.0);
    // 2. Invisible target (not in view.atoms): non-override w/o RESET_ALPHA, w/ RESET_ALPHA, and override=1.
    let img_invis_inherit = make_img(&mut vm, invis_target, "invis_hud", 2.0 + 16.0 + 64.0, false, 255.0);
    let img_invis_reset = make_img(&mut vm, invis_target, "invis_reset", 2.0 + 4.0 + 16.0 + 64.0, false, 255.0);
    let img_invis_ovr = make_img(&mut vm, invis_target, "invis_ovr", 0.0, true, 255.0);
    // 3. vis_contents child (alpha=100, no RESET_ALPHA) and child with RESET_ALPHA (alpha=128).
    let img_vis_child = make_img(&mut vm, vis_child, "vc_hud", 0.0, false, 255.0);
    let img_vis_child_reset = make_img(&mut vm, vis_child_reset, "vcr_hud", 0.0, false, 255.0);
    // 4. Screen HUD anchor (alpha=80): non-override w/o RESET_ALPHA vs w/ RESET_ALPHA.
    let img_screen_inherit = make_img(&mut vm, hud_box, "scr_hud", 0.0, false, 255.0);
    let img_screen_reset = make_img(&mut vm, hud_box, "scr_reset", 4.0, false, 255.0);
    vm.set_var(
        &Value::Ref(client),
        "images",
        Value::list(vec![
            Value::Ref(img_sechud),
            Value::Ref(img_invis_inherit),
            Value::Ref(img_invis_reset),
            Value::Ref(img_invis_ovr),
            Value::Ref(img_vis_child),
            Value::Ref(img_vis_child_reset),
            Value::Ref(img_screen_inherit),
            Value::Ref(img_screen_reset),
        ]),
    )
    .unwrap();

    // Animate target alpha 255 -> 20 over 15 ds (MODsuit stealth).
    let mut frame = crate::interp::Frame::new(Value::Null, Value::Null);
    vm.call_global_pub(
        &mut frame,
        "animate",
        vec![
            (None, Value::Ref(target)),
            (Some("alpha".into()), Value::Num(20.0)),
            (Some("time".into()), Value::Num(15.0)),
        ],
    )
    .unwrap();

    let next_view = |vm: &mut Vm| -> serde_json::Value {
        vm.send_views();
        let wire = peer.rx.try_iter().find(|w| w.starts_with("{\"t\":\"view\"")).unwrap();
        serde_json::from_str(&wire).unwrap()
    };

    let v0 = next_view(&mut vm);
    let atoms0 = v0["atoms"].as_array().unwrap();
    let find_atom = |rows: &[serde_json::Value], id: ObjId| {
        rows.iter().find(|r| r[0].as_u64() == Some(u64::from(id.0))).cloned()
    };

    // Visible target carries a=20 and live alpha animation; SecHUD row references target without
    // pre-baking a=20 so clients interpolate live with target's animation.
    let target_row = find_atom(atoms0, target).expect("visible target must be in atoms");
    assert_eq!(target_row[5]["a"].as_f64(), Some(20.0));
    assert!(target_row[5]["an"].is_array());
    let sechud_row = find_atom(atoms0, img_sechud).expect("SecHUD image must be in atoms");
    assert_eq!(sechud_row[7].as_u64(), Some(u64::from(target.0)));
    assert!(sechud_row[5].get("a").is_none(), "visible-loc image lets client inherit live loc alpha");

    // Invisible target is absent from atoms -> server folds loc.alpha=50 only into non-override w/o RESET_ALPHA.
    assert!(find_atom(atoms0, invis_target).is_none());
    let invis_inherit_row = find_atom(atoms0, img_invis_inherit).unwrap();
    assert_eq!(invis_inherit_row[5]["a"].as_f64(), Some(50.0));
    let invis_reset_row = find_atom(atoms0, img_invis_reset).unwrap();
    assert!(invis_reset_row[5].get("a").is_none(), "RESET_ALPHA ignores invisible loc alpha");
    let invis_ovr_row = find_atom(atoms0, img_invis_ovr).unwrap();
    assert!(invis_ovr_row[5].get("a").is_none(), "override=1 ignores invisible loc alpha");

    // vis_contents child: folds child's own alpha=100; child with RESET_ALPHA folds 128 AND sets RESET_ALPHA.
    let vc_row = find_atom(atoms0, img_vis_child).unwrap();
    assert_eq!(vc_row[5]["a"].as_f64(), Some(100.0));
    assert_eq!((vc_row[5].get("f").and_then(|v| v.as_f64()).unwrap_or(0.0) as i32) & 4, 0);
    let vcr_row = find_atom(atoms0, img_vis_child_reset).unwrap();
    assert_eq!(vcr_row[5]["a"].as_f64(), Some(128.0));
    assert_ne!(
        (vcr_row[5]["f"].as_f64().unwrap_or(0.0) as i32) & 4,
        0,
        "child RESET_ALPHA prevents double-inheriting vis_parent"
    );

    // ScreenImage inherits screen anchor's alpha=80 unless RESET_ALPHA is set.
    let screen0 = v0["screen"].as_array().unwrap();
    let scr_inherit = find_atom(screen0, img_screen_inherit).unwrap();
    assert_eq!(scr_inherit[3]["a"].as_f64(), Some(80.0));
    let scr_reset = find_atom(screen0, img_screen_reset).unwrap();
    assert!(scr_reset[3].get("a").is_none(), "ScreenImage with RESET_ALPHA stays opaque");

    // Mutate invisible target alpha 50 -> 0 -> 255: row must invalidate and update both times.
    vm.set_var(&Value::Ref(invis_target), "alpha", Value::Num(0.0)).unwrap();
    let v1 = next_view(&mut vm);
    assert_eq!(find_atom(v1["atoms"].as_array().unwrap(), img_invis_inherit).unwrap()[5]["a"].as_f64(), Some(0.0));

    vm.set_var(&Value::Ref(invis_target), "alpha", Value::Num(255.0)).unwrap();
    let v2 = next_view(&mut vm);
    assert!(find_atom(v2["atoms"].as_array().unwrap(), img_invis_inherit).unwrap()[5].get("a").is_none());
}

#[test]
fn mouse_drag_pointer_wire_view_and_runtime_mutation_delta() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("dp_wire.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
    mouse_drag_pointer = MOUSE_ACTIVE_POINTER
/obj/static_prop
    icon = 'prop.dmi'
    mouse_drag_pointer = 0
/obj/item/tool
    icon = 'tool.dmi'
    mouse_drag_pointer = MOUSE_ACTIVE_POINTER
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
    mouse_drag_pointer = MOUSE_ACTIVE_POINTER
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let tile = *vm.grid.get(&(3, 3, 1)).unwrap();
    let prop = vm.instantiate(vm.find_type("/obj/static_prop").unwrap()).unwrap();
    vm.relocate(prop, Some(tile));
    let tool = vm.instantiate(vm.find_type("/obj/item/tool").unwrap()).unwrap();
    vm.relocate(tool, Some(tile));
    let peer = join(&mut vm, "DragTester", false);

    let next_view = |vm: &mut Vm| -> serde_json::Value {
        vm.send_views();
        let wire = peer.rx.try_iter().find(|w| w.starts_with("{\"t\":\"view\"")).unwrap();
        serde_json::from_str(&wire).unwrap()
    };
    let find_atom = |v: &serde_json::Value, id: ObjId| {
        v["atoms"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[0].as_u64() == Some(u64::from(id.0)))
            .cloned()
            .unwrap()
    };

    let v0 = next_view(&mut vm);
    assert!(find_atom(&v0, tile)[5].get("dp").is_none(), "turf must never emit dp");
    assert!(find_atom(&v0, prop)[5].get("dp").is_none(), "static_prop with mouse_drag_pointer=0 omits dp");
    assert_eq!(find_atom(&v0, tool)[5]["dp"], 1, "draggable tool emits dp=1");

    // Mutate mouse_drag_pointer at runtime: view row proof/cache must invalidate and update wire dp.
    vm.set_var(&Value::Ref(prop), "mouse_drag_pointer", Value::Num(1.0)).unwrap();
    vm.set_var(&Value::Ref(tool), "mouse_drag_pointer", Value::Num(0.0)).unwrap();
    let v1 = next_view(&mut vm);
    assert_eq!(find_atom(&v1, prop)[5]["dp"], 1, "runtime enable of mouse_drag_pointer must update wire view");
    assert!(find_atom(&v1, tool)[5].get("dp").is_none(), "runtime disable of mouse_drag_pointer must clear wire dp");
}

#[test]
fn client_images_float_layer_inherits_loc_layer_and_updates_dynamically() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("image_float_layer.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
    icon_state = "floor"
/obj/airlock
    icon = 'door.dmi'
    icon_state = "closed"
    layer = 3.1
/obj/vis_host
    icon = 'host.dmi'
    icon_state = "host"
    layer = 3.6
/obj/vis_child
    icon = 'child.dmi'
    icon_state = "child"
    layer = 2.5
    vis_flags = 8
/obj/hud_box
    icon = 'hud.dmi'
    icon_state = "slot"
    screen_loc = "WEST+1,SOUTH+1"
    plane = 40
    layer = 20
/mob/viewer
    icon = 'human.dmi'
    icon_state = "ai"
/world/New()
    ..()
    var/obj/airlock/D = new(locate(3, 3, 1))
    D.tag = "door"
    var/obj/vis_host/VH = new(locate(4, 3, 1))
    VH.tag = "vis_host"
    var/obj/vis_child/VC = new()
    VC.tag = "vis_child"
    VH.vis_contents += VC
/client/New()
    mob = new /mob/viewer(locate(3, 3, 1))
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let door = vm.tags["door"];
    let vis_child = vm.tags["vis_child"];
    let peer = join(&mut vm, "StationAI", false);
    let client = peer.id;
    let img_ty = vm.find_type("/image").unwrap();
    let hud_box = vm.instantiate(vm.find_type("/obj/hud_box").unwrap()).unwrap();
    vm.set_var(&Value::Ref(client), "screen", Value::list(vec![Value::Ref(hud_box)])).unwrap();

    // 1. Diagnostic airlock HUD image with default FLOAT_LAYER (-1) anchored to closed airlock (layer = 3.1).
    let diag_img = vm.instantiate(img_ty).unwrap();
    vm.set_var(&Value::Ref(diag_img), "icon", Value::cached_resource("hud.dmi")).unwrap();
    vm.set_var(&Value::Ref(diag_img), "icon_state", Value::str("electrified")).unwrap();
    vm.set_var(&Value::Ref(diag_img), "loc", Value::Ref(door)).unwrap();

    // 2. Explicit positive layer image must preserve its own layer (5.2) instead of inheriting loc.layer.
    let explicit_img = vm.instantiate(img_ty).unwrap();
    vm.set_var(&Value::Ref(explicit_img), "icon", Value::cached_resource("hud.dmi")).unwrap();
    vm.set_var(&Value::Ref(explicit_img), "icon_state", Value::str("bolt")).unwrap();
    vm.set_var(&Value::Ref(explicit_img), "layer", Value::Num(5.2)).unwrap();
    vm.set_var(&Value::Ref(explicit_img), "loc", Value::Ref(door)).unwrap();

    // 3. FLOAT_LAYER image anchored to a vis_contents child with VIS_INHERIT_LAYER inherits vis_host's layer (3.6).
    let vis_img = vm.instantiate(img_ty).unwrap();
    vm.set_var(&Value::Ref(vis_img), "icon", Value::cached_resource("hud.dmi")).unwrap();
    vm.set_var(&Value::Ref(vis_img), "icon_state", Value::str("vis_badge")).unwrap();
    vm.set_var(&Value::Ref(vis_img), "loc", Value::Ref(vis_child)).unwrap();

    // 4. FLOAT_LAYER screen image anchored to a HUD box (layer = 20) inherits layer = 20.
    let screen_img = vm.instantiate(img_ty).unwrap();
    vm.set_var(&Value::Ref(screen_img), "icon", Value::cached_resource("hud.dmi")).unwrap();
    vm.set_var(&Value::Ref(screen_img), "icon_state", Value::str("hud_badge")).unwrap();
    vm.set_var(&Value::Ref(screen_img), "loc", Value::Ref(hud_box)).unwrap();

    vm.set_var(
        &Value::Ref(client),
        "images",
        Value::list(vec![
            Value::Ref(diag_img),
            Value::Ref(explicit_img),
            Value::Ref(vis_img),
            Value::Ref(screen_img),
        ]),
    )
    .unwrap();

    let next_msg = |vm: &mut Vm| -> serde_json::Value {
        vm.send_views();
        let wire = peer.rx.try_iter().find(|w| w.starts_with("{\"t\":\"view")).unwrap();
        serde_json::from_str(&wire).unwrap()
    };
    let find_row = |arr: &serde_json::Value, id: ObjId| {
        arr.as_array()
            .unwrap()
            .iter()
            .find(|r| r[0].as_u64() == Some(u64::from(id.0)))
            .cloned()
    };

    let v0 = next_msg(&mut vm);
    let diag_l0 = find_row(&v0["atoms"], diag_img).unwrap()[5]["l"].as_f64().unwrap();
    assert!((diag_l0 - 3.1).abs() < 1e-4, "closed airlock HUD image should inherit 3.1, got {diag_l0}");
    let exp_l0 = find_row(&v0["atoms"], explicit_img).unwrap()[5]["l"].as_f64().unwrap();
    assert!((exp_l0 - 5.2).abs() < 1e-4, "explicit positive layer should remain 5.2, got {exp_l0}");
    let vis_l0 = find_row(&v0["atoms"], vis_img).unwrap()[5]["l"].as_f64().unwrap();
    assert!((vis_l0 - 3.6).abs() < 1e-4, "vis_contents VIS_INHERIT_LAYER image should inherit 3.6, got {vis_l0}");
    let scr_l0 = find_row(&v0["screen"], screen_img).unwrap()[3]["l"].as_f64().unwrap();
    assert!((scr_l0 - 20.0).abs() < 1e-4, "screen image should inherit HUD box layer 20, got {scr_l0}");

    // Opening the airlock lowers its layer from CLOSED_DOOR_LAYER (3.1) to OPEN_DOOR_LAYER (2.7):
    // Placement::Image cache must invalidate and push updated layer 2.7 for the FLOAT_LAYER image.
    vm.set_var(&Value::Ref(door), "layer", Value::Num(2.7)).unwrap();
    let v1 = next_msg(&mut vm);
    let diag_l1 = find_row(&v1["atoms"], diag_img)
        .expect("opening airlock must resend FLOAT_LAYER image with updated loc_layer")[5]["l"]
        .as_f64()
        .unwrap();
    assert!((diag_l1 - 2.7).abs() < 1e-4, "open airlock HUD image should update to 2.7, got {diag_l1}");
    assert!(
        find_row(&v1["atoms"], explicit_img).is_some(),
        "explicit-layer image still tracks updated placement cleanly"
    );
}

#[test]
fn multiz_openspace_vis_contents_deduplicates_multitile_movable_and_invalidates_on_anchor_move() {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("multiz_bsa_proof.dme");
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 7
    maxy = 5
    maxz = 2
    view = 3
/turf/floor
    icon = 'floor.dmi'
    icon_state = "steel"
/turf/openspace
    icon = 'space.dmi'
    icon_state = "open"
/obj/machinery/bsa/full
    icon = 'bsa.dmi'
    icon_state = "cannon"
    bound_width = 96
    bound_x = -32
/mob/viewer
    icon = 'human.dmi'
    icon_state = "observer"
/world/New()
    ..()
    for(var/x = 2 to 6)
        var/turf/below = new /turf/floor(locate(x, 3, 1))
        var/turf/above = new /turf/openspace(locate(x, 3, 2))
        above.vis_contents += below
    var/obj/machinery/bsa/full/B = new(locate(3, 3, 1))
    B.tag = "bsa"
/client/New()
    mob = new /mob/viewer(locate(4, 3, 2))
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();

    let bsa = vm.tags["bsa"];
    let t2_z1 = *vm.grid.get(&(2, 3, 1)).unwrap();
    let t3_z1 = *vm.grid.get(&(3, 3, 1)).unwrap();
    let t4_z1 = *vm.grid.get(&(4, 3, 1)).unwrap();
    let t5_z1 = *vm.grid.get(&(5, 3, 1)).unwrap();
    let t2_z2 = *vm.grid.get(&(2, 3, 2)).unwrap();
    let t3_z2 = *vm.grid.get(&(3, 3, 2)).unwrap();
    let t4_z2 = *vm.grid.get(&(4, 3, 2)).unwrap();
    assert_eq!(vm.obj(bsa).unwrap().loc, Some(t3_z1));
    assert!(vm.ext.bound_locs[&bsa].contains(&t2_z1));
    assert!(vm.ext.bound_locs[&bsa].contains(&t4_z1));

    // Capture `Proof::Revision` (with `TurfChildDep`) for all three overlapped z=2 openspace turfs.
    let mut scratch = Vec::new();
    let p2 = proof::Proof::capture(&mut vm, t2_z2, &mut scratch).expect("proof for left openspace");
    let p3 = proof::Proof::capture(&mut vm, t3_z2, &mut scratch).expect("proof for anchor openspace");
    let p4 = proof::Proof::capture(&mut vm, t4_z2, &mut scratch).expect("proof for right openspace");
    assert!(matches!(p2, proof::Proof::Revision(_, Some(_))));
    assert!(matches!(p3, proof::Proof::Revision(_, Some(_))));
    assert!(matches!(p4, proof::Proof::Revision(_, Some(_))));
    assert!(p2.matches(&mut vm, t2_z2, &mut scratch));
    assert!(p3.matches(&mut vm, t3_z2, &mut scratch));
    assert!(p4.matches(&mut vm, t4_z2, &mut scratch));

    // Connect a delta-enabled client on z=2 and verify BSA is serialized ONLY ONCE (on `(3,3,2)`).
    let peer = join(&mut vm, "DeckWatcher", true);
    let next_msg = |vm: &mut Vm| -> serde_json::Value {
        vm.send_views();
        let wire = peer.rx.try_iter().find(|w| w.starts_with("{\"t\":\"view")).unwrap();
        serde_json::from_str(&wire).unwrap()
    };
    let count_bsa_in_app = |app: &serde_json::Value| -> usize {
        app["o"]
            .as_array()
            .map_or(0, |arr| arr.iter().filter(|c| c["i"] == "bsa.dmi" && c["s"] == "cannon").count())
    };
    let row_by_id = |v: &serde_json::Value, id: ObjId| -> Option<serde_json::Value> {
        v["atoms"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r[0].as_u64() == Some(u64::from(id.0)))
            .cloned()
    };

    let v0 = next_msg(&mut vm);
    assert_eq!(count_bsa_in_app(&row_by_id(&v0, t2_z2).unwrap()[5]), 0);
    assert_eq!(count_bsa_in_app(&row_by_id(&v0, t3_z2).unwrap()[5]), 1);
    assert_eq!(count_bsa_in_app(&row_by_id(&v0, t4_z2).unwrap()[5]), 0);
    let total_v0: usize = v0["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| count_bsa_in_app(&r[5]))
        .sum();
    assert_eq!(total_v0, 1, "BSA must appear exactly once across all z=2 openspace turfs: {v0}");

    // Relocate BSA east from `(3,3,1)` to `(4,3,1)`. Both `t3_z1` and `t4_z1` STILL have `bsa`
    // in `contents` via `bound_locs` (`bound_x = -32`, `bound_width = 96` spans `x=3..=5`), so
    // only an anchor-aware `TurfChildDep::current()` detects the anchor shift!
    vm.relocate(bsa, Some(t4_z1));
    assert_eq!(vm.obj(bsa).unwrap().loc, Some(t4_z1));
    assert!(vm.obj(t3_z1).unwrap().contents.iter().any(|id| id == bsa));
    assert!(vm.obj(t4_z1).unwrap().contents.iter().any(|id| id == bsa));
    assert!(vm.obj(t5_z1).unwrap().contents.iter().any(|id| id == bsa));

    assert!(
        p2.matches(&mut vm, t2_z2, &mut scratch),
        "unaffected left openspace turf stays valid when non-anchored bound_locs entry leaves"
    );
    assert!(
        !p3.matches(&mut vm, t3_z2, &mut scratch),
        "old anchor openspace turf must invalidate even though BSA remains in t3_z1.contents via bound_locs"
    );
    assert!(
        !p4.matches(&mut vm, t4_z2, &mut scratch),
        "new anchor openspace turf must invalidate even though BSA was already in t4_z1.contents via bound_locs"
    );

    // Next delta view must clear BSA from `(3,3,2)` and emit BSA on `(4,3,2)`.
    let v1 = next_msg(&mut vm);
    assert_eq!(
        count_bsa_in_app(&row_by_id(&v1, t3_z2).expect("old anchor row must resend")[5]),
        0,
        "old anchor openspace turf must no longer serialize BSA"
    );
    assert_eq!(
        count_bsa_in_app(&row_by_id(&v1, t4_z2).expect("new anchor row must resend")[5]),
        1,
        "new anchor openspace turf must serialize BSA once"
    );
}

#[test]
fn sight_shade_follows_ws_query_and_live_sight_toggle_without_reconnect() {
    use dmrun_protocol::binary_view::{BinaryViewFrame, OrderOp, OrderUpdate, decode_view_frame};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, atomic::AtomicU64, mpsc};
    use std::time::Duration;
    use tungstenite::Message;

    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("sight_toggle.dme");
    // 9x9 grid, player at (5, 5) with view=4 (covers 1..=9 x 1..=9).
    // Wall at (7, 5) (2 tiles east of player) blocks center-to-center visual_visibility
    // to (9, 6), while ray_line_of_sight reveals partially-lit (9, 6) for the GPU FoW shader.
    std::fs::write(
        &dme,
        r#"
/world
    maxx = 9
    maxy = 9
    maxz = 1
    view = 4
    turf = /turf/floor
/turf/floor
    icon = 'floor.dmi'
    opacity = 0
/turf/wall
    icon = 'wall.dmi'
    opacity = 1
/obj/marker
    icon = 'marker.dmi'
    name = "corner-marker"
/mob/Login()
    ..()
    loc = locate(5, 5, 1)
/world/New()
    ..()
    new /turf/wall(locate(7, 5, 1))
    new /obj/marker(locate(9, 6, 1))
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let marker_id = vm
        .obj(*vm.grid.get(&(9, 6, 1)).unwrap())
        .unwrap()
        .contents
        .iter()
        .next()
        .expect("corner marker at (9,6)");

    let (events, recv) = mpsc::channel();
    let addr = (0..5)
        .find_map(|_| {
            let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                .ok()
                .map(|_| addr)
        })
        .expect("loopback listener");
    let timeout = Duration::from_secs(4);
    let open = |q: &str| {
        let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        tungstenite::client(format!("ws://{addr}/?{q}"), stream).unwrap().0
    };

    // Connect two clients: FoWOff without `?sight=shade` (but with `sight_turf=1`),
    // and FoWOn with `?sight=shade&sight_turf=1`.
    let mut ws_off = open("key=FoWOff&view=bin&sight_turf=1");
    let mut ws_on = open("key=FoWOn&view=bin&sight=shade&sight_turf=1");
    let mut conn_clients = std::collections::HashMap::new();
    let mut off_client = None;
    let mut on_client = None;
    for _ in 0..2 {
        let crate::net::NetEvent::Connect { conn, login, out } = recv.recv_timeout(timeout).unwrap() else {
            panic!("expected connect");
        };
        let key = login.key.clone();
        let cid = vm.connect(&login, out);
        conn_clients.insert(conn, cid);
        if key == "FoWOff" {
            off_client = Some(cid);
        } else {
            on_client = Some(cid);
        }
    }
    let off_client = off_client.unwrap();
    let on_client = on_client.unwrap();
    assert!(!vm.clients[&off_client].out.sight_shade());
    assert!(vm.clients[&on_client].out.sight_shade());

    let read_dmrb = |ws: &mut tungstenite::WebSocket<TcpStream>| -> BinaryViewFrame {
        loop {
            if let Message::Binary(b) = ws.read().unwrap() {
                if b.starts_with(b"DMRB") {
                    break decode_view_frame(&b).unwrap();
                }
            }
        }
    };
    let apply_order = |order: &mut Vec<u32>, frame: &BinaryViewFrame| {
        if !frame.header.is_delta {
            *order = frame.atoms.iter().map(|a| a.id).collect();
            return;
        }
        match &frame.atom_order {
            OrderUpdate::Full(ids) => {
                *order = ids.clone();
            }
            OrderUpdate::Runs(ops) => {
                let mut next = Vec::new();
                for op in ops {
                    match op {
                        OrderOp::CopyRun { start, len } => {
                            let s = *start as usize;
                            let e = s + *len as usize;
                            next.extend_from_slice(&order[s..e]);
                        }
                        OrderOp::Literal(id) => {
                            next.push(*id);
                        }
                    }
                }
                *order = next;
            }
            OrderUpdate::Unchanged => {}
        }
    };

    vm.send_views();
    let f_off0 = read_dmrb(&mut ws_off);
    let f_on0 = read_dmrb(&mut ws_on);
    let mut off_ids = Vec::new();
    let mut on_ids = Vec::new();
    apply_order(&mut off_ids, &f_off0);
    apply_order(&mut on_ids, &f_on0);

    // Initially: FoWOff uses exact visual_visibility (no shade masks, marker at (9,6) culled),
    // while FoWOn uses ray_line_of_sight (all 3 FoW masks present, partially-lit (9,6) sent).
    assert_eq!(f_off0.extras.sight_shade, None);
    assert_eq!(f_off0.extras.sight_opaque, None);
    assert_eq!(f_off0.extras.sight_turf_opaque, None);
    assert!(
        !off_ids.contains(&marker_id.0),
        "FoWOff client must use exact visual_visibility and NOT receive unmasked partially-lit (9,6)"
    );

    assert!(f_on0.extras.sight_shade.is_some());
    assert!(f_on0.extras.sight_opaque.is_some());
    assert!(f_on0.extras.sight_turf_opaque.is_some());
    assert!(
        on_ids.contains(&marker_id.0),
        "FoWOn client must use ray_line_of_sight and receive partially-lit (9,6) for GPU FoW"
    );

    // Live runtime toggle without reconnecting: FoWOff -> ON, FoWOn -> OFF!
    ws_off.send(Message::Text(r#"{"t":"sight","shade":true}"#.into())).unwrap();
    ws_on.send(Message::Text(r#"{"t":"sight","shade":false}"#.into())).unwrap();
    for _ in 0..2 {
        let crate::net::NetEvent::Input { conn, text } = recv.recv_timeout(timeout).unwrap() else {
            panic!("expected sight toggle input");
        };
        vm.handle_input(conn_clients[&conn], &text);
    }
    assert!(vm.clients[&off_client].out.sight_shade());
    assert!(!vm.clients[&on_client].out.sight_shade());

    // handle_input must have immediately pushed refreshed views without waiting for another tick!
    let f_off1 = read_dmrb(&mut ws_off);
    let f_on1 = read_dmrb(&mut ws_on);
    apply_order(&mut off_ids, &f_off1);
    apply_order(&mut on_ids, &f_on1);

    assert!(f_off1.extras.sight_shade.is_some(), "toggling FoW ON must send sight_shade");
    assert!(f_off1.extras.sight_opaque.is_some(), "toggling FoW ON must send sight_opaque");
    assert!(
        f_off1.extras.sight_turf_opaque.is_some(),
        "toggling FoW ON must send sight_turf_opaque when sight_turf=1 was negotiated on connect"
    );
    assert!(
        off_ids.contains(&marker_id.0),
        "toggling FoW ON must immediately reveal partially-lit (9,6)"
    );

    assert_eq!(f_on1.extras.sight_shade, None, "toggling FoW OFF must stop sending sight_shade");
    assert_eq!(f_on1.extras.sight_opaque, None, "toggling FoW OFF must stop sending sight_opaque");
    assert_eq!(f_on1.extras.sight_turf_opaque, None, "toggling FoW OFF must stop sending sight_turf_opaque");
    assert!(
        !on_ids.contains(&marker_id.0),
        "toggling FoW OFF must immediately switch back to exact visual_visibility and hide (9,6)"
    );

    let _ = ws_off.close(None);
    let _ = ws_on.close(None);
}
