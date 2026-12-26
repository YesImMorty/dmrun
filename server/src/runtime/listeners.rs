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
    skin_json: Option<serde_json::Value>,
    skin_fonts: serde_json::Value,
    skin_source: Option<String>,
    asset_cdn: Option<net::AssetCdn>,
    status: &net::ServerStatus,
    tx: &std::sync::mpsc::Sender<net::NetEvent>,
    admin: Option<Arc<hot_reload::Admin>>,
) -> anyhow::Result<()> {
    let boot::Resources { icons, web_icons } = resources;
    let http_port = settings.http_port;
    let ws_port = settings.ws_port;
    let byond_topic_port = settings.byond_topic_port;
    let byond_native_port = settings.byond_native_port;
    if let Some(port) = byond_topic_port.filter(|p| Some(*p) != byond_native_port) {
        net::spawn_byond_topic((bind_ip, port).into(), tx.clone())?;
        eprintln!("[net] BYOND world.Topic listening on port {port}");
    }
    *status.lock().unwrap() = vm.server_status().to_string();
    let client_dir = net::client_dir();
    let skin = skin_json
        .map(|s| s.to_string())
        .unwrap_or_else(|| serde_json::json!({ "windows": {}, "fonts": skin_fonts }).to_string());
    let next_conn = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
    if let Some(port) = byond_native_port {
        let world_name = vm.server_status()["name"]
            .as_str()
            .unwrap_or("")
            .to_string();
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
        let world_hub = match vm.get_var(&value::Value::Ref(vm.world), "hub") {
            Ok(value::Value::Text(text)) => text.flat().to_string(),
            _ => String::new(),
        };
        let icon_size = match vm.get_var(&value::Value::Ref(vm.world), "icon_size") {
            Ok(value::Value::Num(n)) if n >= 1.0 => {
                n.round().clamp(1.0, f32::from(u16::MAX)) as u16
            }
            _ => 32,
        };
        let tick_ms = (vm.tick_lag() * 100.0).round().clamp(1.0, u32::MAX as f32) as u32;
        let caps = vm.native_client_caps();
        byond_native::spawn(
            (bind_ip, port).into(),
            tx.clone(),
            next_conn.clone(),
            world_name,
            crate::standby::native_view(view),
            resources,
            skin_source,
            world_hub,
            byond_topic_port == Some(port),
            tick_ms,
            icon_size,
            caps,
        )?;
        if byond_topic_port == Some(port) {
            eprintln!("[net] BYOND world.Topic shares native port {port}");
        }
        eprintln!("[net] BYOND native sessions on port {port}");
    }
    net::spawn_http(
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
    )?;
    if ws_port != http_port {
        net::spawn_ws((bind_ip, ws_port).into(), tx.clone(), next_conn)?;
    }
    Ok(())
}
