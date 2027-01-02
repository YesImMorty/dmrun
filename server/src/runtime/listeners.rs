//! Start the shared world.Topic, native, HTTP and WebSocket listeners.
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn start(
    vm: &mut interp::Vm,
    settings: &ResolvedRunSettings,
    bind_ip: std::net::IpAddr,
    dme: &Path,
    dme_dir: &Path,
    resources: boot::Resources,
    declared_resources: &[String],
    skin_json: Option<serde_json::Value>,
    skin_fonts: serde_json::Value,
    skin_source: Option<String>,
    asset_cdn: Option<net::AssetCdn>,
    status: &net::ServerStatus,
    tx: &std::sync::mpsc::Sender<net::NetEvent>,
    admin: Option<Arc<hot_reload::Admin>>,
    branding: net::LiveServerBranding,
) -> anyhow::Result<Option<net::ss14::Ss14Handle>> {
    let boot::Resources { icons, web_icons } = resources;
    let http_port = settings.http_port;
    let ws_port = settings.ws_port;
    let byond_topic_port = settings.byond_topic_port;
    let byond_native_port = settings.byond_native_port;
    if let Some(port) = byond_topic_port.filter(|p| Some(*p) != byond_native_port) {
        net::spawn_byond_topic((bind_ip, port).into(), tx.clone())?;
        eprintln!("[net] BYOND world.Topic listening on port {port}");
    }
    crate::byond::hub::configure_address(
        vm.ext.byond_hub_address_override.clone().unwrap_or_default(),
    );
    let initial_status = vm.server_status();
    let initial_server_name = initial_status["name"].as_str().unwrap_or("").to_owned();
    *status.lock().unwrap() = initial_status.to_string();
    let client_dir = net::client_dir();
    let skin = skin_json
        .map(|s| s.to_string())
        .unwrap_or_else(|| serde_json::json!({ "windows": {}, "fonts": skin_fonts }).to_string());
    let next_conn = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
    let ss14_dmf = skin_source.clone();
    if let Some(port) = byond_native_port {
        let args: Vec<_> = std::env::args_os().collect();
        let archive = args
            .iter()
            .position(|a| a == "--byond-rsc")
            .map(|i| {
                args.get(i + 1)
                    .map(PathBuf::from)
                    .context("--byond-rsc needs a file")
            })
            .transpose()?;
        let required = archive.is_some();
        let archive = archive.unwrap_or_else(|| dme.with_extension("rsc"));
        let resources = byond_resources::Resources::load(dme_dir, icons, &archive, required)?;
        let resources =
            resources.bind_vm_slots(vm.resource_refs.borrow().values_by_id().map(AsRef::as_ref));
        let resources = std::sync::Arc::new(resources);
        vm.ext.native_resources = Some(resources.clone());
        let (rx, ry) = vm.world_view_extent();
        let dimensions = [vm.maxx, vm.maxy, rx, ry].map(|v| v.clamp(0, i32::from(u16::MAX)) as u16);
        let [mx, my, rx, ry] = dimensions;
        let view = world::native_view::encode_view_resize(mx, my, rx, ry, [1; 4]);
        let world_hub = vm.effective_byond_hub();
        let tick_ms = (vm.tick_lag() * 100.0).round().clamp(1.0, u32::MAX as f32) as u32;
        let caps = vm.native_client_caps();
        let initial_package = vm.native_compiled_resource_package();
        byond_native::spawn(
            (bind_ip, port).into(),
            tx.clone(),
            next_conn.clone(),
            crate::standby::native_view(view),
            resources,
            skin_source,
            world_hub,
            byond_topic_port == Some(port),
            tick_ms,
            vm.native_map_layout(),
            caps,
            initial_package,
            vm.rsc_root.clone(),
        )?;
        if byond_topic_port == Some(port) {
            eprintln!("[net] BYOND world.Topic shares native port {port}");
        }
        eprintln!("[net] BYOND native sessions on port {port}");
        *status.lock().unwrap() = vm.server_status().to_string();
    }
    let ss14_handle = if let Some(ss14_cli) = settings.ss14.clone() {
        let (iw, ih) = vm.world_icon_size();
        let tick_rate = (10.0 / vm.tick_lag().max(0.05)).round().clamp(1.0, 120.0) as u16;
        let max_players = settings
            .max_players
            .map(|n| n.min(usize::MAX as u64) as usize)
            .unwrap_or(256);
        let verb_catalog = net::ss14::extract_world_verbs(vm);
        let initial_map = world::mapping_mode::read_live_map_name(vm);
        let (initial_round_id, initial_run_level) = net::ss14::read_live_ss14_meta(vm);
        let handle = net::ss14::spawn(
            net::ss14::Ss14RuntimeConfig {
                bind_ip,
                cli: ss14_cli,
                dme_dir: dme_dir.to_path_buf(),
                rsc_root: vm.rsc_root.clone(),
                server_name: initial_server_name,
                explicit_server_name: settings.server_name.clone(),
                initial_map,
                initial_round_id,
                initial_run_level,
                max_players,
                tick_rate,
                icon_size: (i32::from(iw), i32::from(ih)),
                default_view: vm.world_view_extent(),
                dmf_source: ss14_dmf,
                verb_catalog,
                declared_resources: declared_resources.to_vec(),
                rsc_cache: vm.ext.rsc_cache.clone(),
                web_icons: Arc::new(web_icons.clone()),
            },
            tx.clone(),
            next_conn.clone(),
        )?;
        eprintln!("[net] SS14/OpenDream HTTP+UDP listening on {}", handle.local_addr());
        Some(handle)
    } else {
        None
    };
    net::spawn_http_with_branding(
        (bind_ip, http_port).into(),
        client_dir,
        dme_dir.to_owned(),
        net::CacheFiles::World(vm.ext.rsc_cache.clone(), web_icons),
        skin,
        status.clone(),
        tx.clone(),
        next_conn.clone(),
        byond_topic_port.is_some(),
        asset_cdn,
        admin,
        branding,
    )?;
    if ws_port != http_port {
        net::spawn_ws((bind_ip, ws_port).into(), tx.clone(), next_conn)?;
    }
    Ok(ss14_handle)
}
