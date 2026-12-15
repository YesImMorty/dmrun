//! Install the same environment on initial startup and explicit restore fallback.
use super::*;

#[derive(Default)]
pub(super) struct Resources {
    pub icons: Vec<String>,
    pub web_icons: fast::HashMap<String, String>,
}

pub(super) struct VmShell<'a> {
    pub headless: bool,
    pub gags_cache: Option<PathBuf>,
    pub config: &'a compat::Config,
    pub settings: &'a ResolvedRunSettings,
    pub skin: Option<&'a serde_json::Value>,
    pub capture_logs: bool,
}

impl VmShell<'_> {
    pub fn install(
        &self,
        vm: &mut interp::Vm,
        resources_list: &[String],
        mut resources: Option<&mut Resources>,
    ) -> anyhow::Result<()> {
        let headless = self.headless;
        let http_port = self.settings.http_port;
        let byond_native_port = self.settings.byond_native_port;
        vm.ext.gags.cache_dir = self.gags_cache.clone().map(Into::into);
        vm.headless = headless;
        for path in resources_list {
            let name = value::ResourceName::from(path.as_str());
            if !headless
                && Path::new(path)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("dmi"))
            {
                let reference = vm.resource_ref_string(&name);
                if let Some(resources) = resources.as_deref_mut() {
                    if byond_native_port.is_some() {
                        resources.icons.push(path.clone());
                    }
                    resources.web_icons.insert(reference, path.clone());
                }
            } else {
                if !headless
                    && byond_native_port.is_some()
                    && byond_resources::resource_kind_for_path(path)
                        == Some(byond_resources::RESOURCE_SOUND)
                {
                    if let Some(resources) = resources.as_deref_mut() {
                        resources.icons.push(path.clone());
                    }
                }
                vm.resource_refs.get_mut().intern(&name);
            }
        }
        if let Some(skin) = self.skin {
            vm.ext.skin_controls = skin::collect_controls(skin);
        }
        vm.lenient = self.settings.lenient;
        vm.install_config(self.config)?;
        if !headless {
            vm.ext.world_port = byond_native_port.unwrap_or(http_port);
            if byond_native_port.is_some() {
                vm.ext.world_address =
                    local_ipv4_address().map(|ip| text::Text::plain(&ip.to_string()));
            }
        }
        if self.capture_logs {
            vm.log_sink = Some(std::cell::RefCell::new(Vec::new()));
        }
        Ok(())
    }
}
