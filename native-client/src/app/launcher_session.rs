use super::*;

impl DmrunApp {
    pub(super) fn lookup_server_probe(
        &self,
        address: &str,
        http_base: &str,
    ) -> Option<&WebServerProbe> {
        let trimmed = address.trim();
        let no_slash = trimmed.trim_end_matches('/');
        let base_no_slash = http_base.trim_end_matches('/');
        self.web_launcher
            .probes
            .get(trimmed)
            .or_else(|| self.web_launcher.probes.get(no_slash))
            .or_else(|| self.web_launcher.probes.get(http_base))
            .or_else(|| self.web_launcher.probes.get(base_no_slash))
            .or_else(|| {
                self.web_launcher.probes.iter().find_map(|(k, v)| {
                    let kn = k.trim().trim_end_matches('/');
                    (!kn.is_empty()
                        && (kn.eq_ignore_ascii_case(no_slash)
                            || kn.eq_ignore_ascii_case(base_no_slash)))
                    .then_some(v)
                })
            })
    }

    pub(super) fn cached_session_token_for(
        &self,
        address: &str,
        http_base: &str,
    ) -> Option<String> {
        let trimmed = address.trim();
        let no_slash = trimmed.trim_end_matches('/');
        let base_no_slash = http_base.trim_end_matches('/');
        [http_base, base_no_slash, trimmed, no_slash]
            .into_iter()
            .filter(|k| !k.is_empty())
            .find_map(|k| {
                self.config
                    .session_tokens
                    .get(k)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
    }

    pub(super) fn resolve_sso_domain_for_server(
        &self,
        address: &str,
        http_base: &str,
        explicit_provider_id: &str,
    ) -> Option<(String, String, String, Option<String>)> {
        let probed_sso = self
            .lookup_server_probe(address, http_base)
            .and_then(|p| p.auth_config.as_ref())
            .and_then(|a| a.sso.as_ref())
            .filter(|s| s.enabled);
        let matched_provider = if !explicit_provider_id.trim().is_empty() {
            self.config
                .sso_providers
                .iter()
                .find(|p| p.id.eq_ignore_ascii_case(explicit_provider_id.trim()))
        } else {
            self.config
                .sso_providers
                .iter()
                .find(|p| p.matches_server(address) || p.matches_server(http_base))
        };
        if probed_sso.is_none() && matched_provider.is_none() {
            return None;
        }
        let sso_pid = probed_sso
            .and_then(|s| s.provider_id.as_deref())
            .or_else(|| {
                let p = explicit_provider_id.trim();
                (!p.is_empty()).then_some(p)
            });
        let sso_domain = probed_sso.and_then(|s| s.domain.as_deref());
        let sso_login_url = probed_sso.map(|s| s.login_url.as_str());
        let domain_key = canonical_sso_domain_key(
            http_base,
            sso_pid,
            sso_domain,
            sso_login_url,
            matched_provider,
        )?;
        let provider_id = matched_provider
            .map(|p| p.id.clone())
            .or_else(|| sso_pid.map(str::to_string))
            .unwrap_or_else(|| "community-sso".to_string());
        let label = probed_sso
            .map(|s| s.label.trim())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                matched_provider
                    .map(|p| p.label.trim())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("SSO")
            .to_string();
        let label_en = probed_sso
            .and_then(|s| s.label_en.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                matched_provider
                    .and_then(|p| p.label_en.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_string);
        Some((domain_key, provider_id, label, label_en))
    }

    /// Plan B: Look up a fresh (< 30 days) Community SSO domain session matching this server's
    /// advertised SSO provider/origin so sibling servers auto-reuse login state without popping up
    /// the manual login modal again.
    pub(super) fn find_reusable_sso_domain_session(
        &self,
        address: &str,
        http_base: &str,
    ) -> Option<SsoDomainSession> {
        const MAX_AGE_SECS: i64 = 30 * 86_400;
        let (domain_key, _, _, _) = self.resolve_sso_domain_for_server(address, http_base, "")?;
        let session = self.config.sso_domain_sessions.get(&domain_key)?;
        if session.key.trim().is_empty() && session.ckey.trim().is_empty() {
            return None;
        }
        let age = now_unix_secs().saturating_sub(session.last_verified_at);
        if session.last_verified_at > 0 && age > MAX_AGE_SECS {
            return None;
        }
        Some(session.clone())
    }

    pub(super) fn start_desktop_sso_handoff(
        &mut self,
        ep: &ServerEndpoint,
        addr: &str,
        provider_id: &str,
        sso_action: &str,
        auto_reused_label: Option<&str>,
    ) -> bool {
        let locale = UiLocale::from_code(&self.config.locale);
        let provider = if !provider_id.trim().is_empty() {
            self.config
                .sso_providers
                .iter()
                .find(|p| p.id == provider_id.trim())
                .cloned()
        } else {
            self.config
                .sso_providers
                .iter()
                .find(|p| p.matches_server(addr) || p.matches_server(&ep.http_base))
                .cloned()
        };
        let mut origins = vec![ep.http_base.clone()];
        if let Some(p) = &provider {
            origins.extend(p.allowed_origins.clone());
            if !p.entry_url.trim().is_empty() {
                origins.push(p.entry_url.clone());
            }
            if let Some(login) = p.login_url.as_ref().filter(|s| !s.trim().is_empty()) {
                origins.push(login.clone());
            }
        }
        if let Some(probed_sso) = self
            .lookup_server_probe(addr, &ep.http_base)
            .and_then(|p| p.auth_config.as_ref())
            .and_then(|a| a.sso.as_ref())
        {
            if !probed_sso.entry_url.trim().is_empty() {
                origins.push(probed_sso.entry_url.clone());
            }
            if !probed_sso.login_url.trim().is_empty() {
                origins.push(probed_sso.login_url.clone());
            }
        }
        match DesktopSsoListener::start_with_origins(self.rt.handle(), &ep.http_base, &origins) {
            Ok(mut listener) => {
                let url = if let Some(p) = &provider {
                    listener.build_provider_url(p, &ep.http_base, sso_action)
                } else {
                    listener.build_browser_url(&ep.http_base, sso_action)
                };
                let active_provider_id = provider
                    .as_ref()
                    .map(|p| p.id.clone())
                    .unwrap_or_else(|| provider_id.trim().to_string());
                if let Some((_, _, mut prev_listener)) = self.web_launcher.sso.take() {
                    prev_listener.cancel();
                }
                if !self.is_automated_run() {
                    if let Err(err) = Self::open_external_url(&url) {
                        tracing::warn!(
                            "open_external_url({url}) failed during desktop SSO handoff: {err}"
                        );
                        listener.cancel();
                        self.emit_toast(
                            format!(
                                "{} {err}",
                                locale.tr(
                                    "无法打开系统浏览器完成登录：",
                                    "Failed to open system browser for sign-in:",
                                )
                            ),
                            ToastSeverity::Error,
                            6.0,
                        );
                        return false;
                    }
                }
                self.web_launcher.sso = Some((addr.to_string(), active_provider_id, listener));
                let toast_msg = if let Some(reused) = auto_reused_label {
                    if locale.is_zh() {
                        format!("正在复用「{reused}」登录态自动认证，完成后将直接进入空间站…")
                    } else {
                        format!(
                            "Reusing '{reused}' SSO session — launching automatically once verified..."
                        )
                    }
                } else {
                    locale
                        .tr(
                            "已在浏览器打开登录页面，完成后将自动返回。",
                            "Opened sign-in page in browser; waiting for callback...",
                        )
                        .to_string()
                };
                self.emit_toast(toast_msg, ToastSeverity::Info, 5.0);
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                true
            }
            Err(err) => {
                self.emit_toast(
                    format!(
                        "{} {err}",
                        locale.tr("无法启动本地回调监听：", "Failed to start SSO listener:")
                    ),
                    ToastSeverity::Error,
                    5.0,
                );
                false
            }
        }
    }

    pub(super) fn server_requires_login(&self, address: &str, http_base: &str) -> bool {
        if let Some(auth_cfg) = self
            .lookup_server_probe(address, http_base)
            .and_then(|p| p.auth_config.as_ref())
        {
            return !auth_cfg.mode.eq_ignore_ascii_case("legacy") && !auth_cfg.allow_guest;
        }
        let no_slash = address.trim().trim_end_matches('/');
        let base_no_slash = http_base.trim().trim_end_matches('/');
        if let Some(dir) = self.web_launcher.directory_servers.iter().find(|d| {
            let da = d.address.trim().trim_end_matches('/');
            !da.is_empty()
                && (da.eq_ignore_ascii_case(no_slash) || da.eq_ignore_ascii_case(base_no_slash))
        }) {
            let mode = dir.auth_mode.trim();
            return !mode.is_empty() && !mode.eq_ignore_ascii_case("legacy");
        }
        false
    }

    pub(super) fn prompt_launcher_login(
        &mut self,
        http_base: &str,
        station_name: &str,
        message: &str,
        is_error: bool,
    ) {
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.send_launcher_auth_open(http_base, message, is_error);
        } else {
            self.launcher.open_auth_modal_with_notice(
                self.rt.handle(),
                http_base.to_string(),
                station_name.to_string(),
                message.to_string(),
                is_error,
            );
        }
    }

    pub(super) fn connect_in_place_from_launcher(
        &mut self,
        ep: ServerEndpoint,
        address: &str,
        player_name: Option<&str>,
        session_token: Option<&str>,
        title: Option<&str>,
    ) {
        let trimmed = address.trim();
        let name_override = player_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let token_override = session_token
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let mut resolved_token: Option<String> = None;
        let _ = self.mutate_config_persisted(|cfg| {
            if let Some(name) = name_override.as_ref() {
                cfg.player_name = name.clone();
            }
            if !trimmed.is_empty() {
                cfg.recent_addresses
                    .retain(|a| !a.eq_ignore_ascii_case(trimmed));
                cfg.recent_addresses.insert(0, trimmed.to_string());
                cfg.recent_addresses.truncate(12);
            }
            if let Some(tok) = token_override.as_ref() {
                cfg.session_tokens.insert(ep.http_base.clone(), tok.clone());
                resolved_token = Some(tok.clone());
            } else {
                resolved_token = cfg
                    .session_tokens
                    .get(&ep.http_base)
                    .or_else(|| cfg.session_tokens.get(ep.http_base.trim_end_matches('/')))
                    .cloned();
            }
        });
        self.push_settings_state();
        let effective_player = name_override.unwrap_or_else(|| self.config.player_name.clone());
        let resolved_title = title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| ep.display_host.clone());
        self.connect(ep, effective_player, resolved_token, resolved_title);
    }

    /// If a server launch was paused waiting for authentication against `auth_http_base`,
    /// auto-close the Auth modal and immediately resume entering the game (reconnecting IN-PLACE
    /// when bounced from `--game-window`, or spawning a game window from the Launcher).
    pub(super) fn complete_pending_launch_if_matching(
        &mut self,
        auth_http_base: &str,
        player_name: &str,
        session_token: &str,
        close_toast_msg: &str,
    ) -> bool {
        let Some(pending) = self.pending_launch.as_ref() else {
            return false;
        };
        let auth_norm = normalize_http_base_key(auth_http_base);
        let pending_norm = normalize_http_base_key(&pending.http_base);
        if auth_norm.is_empty() || pending_norm.is_empty() || auth_norm != pending_norm {
            return false;
        }
        let pending = self.pending_launch.take().expect("pending_launch checked");
        if let Some(bridge) = self.ui_bridge.as_ref() {
            bridge.send_launcher_auth_success_close(&pending.http_base, close_toast_msg);
        }
        self.toasts
            .push(close_toast_msg.to_string(), ToastSeverity::Success, 4.0);

        let effective_player = {
            let trimmed = player_name.trim();
            if !trimmed.is_empty() {
                trimmed.to_string()
            } else if let Some(p) = pending
                .player_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                p.to_string()
            } else {
                self.config.player_name.trim().to_string()
            }
        };
        let token_opt = {
            let t = session_token.trim();
            (!t.is_empty()).then(|| t.to_string())
        };

        if pending.in_place {
            if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(pending.address.trim())
                .or_else(|_| parse_address(pending.http_base.trim()))
            {
                self.connect_in_place_from_launcher(
                    ep,
                    &pending.address,
                    (!effective_player.is_empty()).then_some(effective_player.as_str()),
                    token_opt.as_deref(),
                    pending.title.as_deref(),
                );
                return true;
            }
        }
        self.spawn_game_window(
            &pending.address,
            (!effective_player.is_empty()).then_some(effective_player.as_str()),
            token_opt.as_deref(),
            pending.title.as_deref(),
        );
        true
    }

    pub(super) fn launch_game_with_hub_passport(
        &mut self,
        address: &str,
        player_name: Option<&str>,
        session_token: Option<&str>,
        title: Option<&str>,
    ) {
        self.launch_game_with_hub_passport_inner(address, player_name, session_token, title, true);
    }

    pub(super) fn launch_game_with_hub_passport_inner(
        &mut self,
        address: &str,
        player_name: Option<&str>,
        session_token: Option<&str>,
        title: Option<&str>,
        allow_preflight: bool,
    ) {
        if !self.is_automated_run() {
            self.config.refresh_all_from_default();
        }
        let has_override_token = session_token.is_some_and(|s| !s.trim().is_empty());
        if !has_override_token {
            if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(address.trim()) {
                let is_loopback_http = is_loopback_http_url(&ep.http_base);
                let has_cached_session = self
                    .cached_session_token_for(address, &ep.http_base)
                    .is_some();
                // Preflight unprobed servers (and loopback HTTP endpoints, whose ephemeral
                // ports may switch between legacy/auth runs) via fast GET /auth/config (3s
                // timeout) BEFORE spawning `--game-window` so we never bounce on stale probes.
                if allow_preflight
                    && !self.is_automated_run()
                    && (is_loopback_http
                        || (!has_cached_session
                            && self.lookup_server_probe(address, &ep.http_base).is_none()))
                {
                    let locale = UiLocale::from_code(&self.config.locale);
                    let norm_key = normalize_http_base_key(&ep.http_base);
                    let duplicate =
                        self.launch_preflight_in_flight
                            .as_ref()
                            .is_some_and(|(k, at)| {
                                k == &norm_key && at.elapsed() < Duration::from_secs(4)
                            });
                    if duplicate {
                        self.emit_toast(
                            locale.tr(
                                "正在连接站点，请稍候…",
                                "Connecting to station, please wait...",
                            ),
                            ToastSeverity::Info,
                            3.0,
                        );
                        return;
                    }
                    self.launch_preflight_in_flight = Some((norm_key, Instant::now()));
                    self.emit_toast(
                        locale.tr("正在连接站点…", "Connecting to station..."),
                        ToastSeverity::Info,
                        4.0,
                    );
                    let tx = self.web_launcher.bg_tx.clone();
                    let addr_owned = address.to_string();
                    let http_base_owned = ep.http_base.clone();
                    let player_owned = player_name.map(str::to_string);
                    let title_owned = title.map(str::to_string);
                    let ep_clone = ep.clone();
                    self.rt.spawn_blocking(move || {
                        let (auth_config, reachable) =
                            fetch_auth_config_fast(&ep_clone, Duration::from_secs(3));
                        let _ = tx.send(WebLauncherBgMsg::LaunchPreflight {
                            address: addr_owned,
                            http_base: http_base_owned,
                            player_name: player_owned,
                            title: title_owned,
                            auth_config,
                            reachable,
                        });
                    });
                    return;
                }

                if !has_cached_session {
                    let probe_auth = self
                        .lookup_server_probe(address, &ep.http_base)
                        .and_then(|p| p.auth_config.as_ref());
                    let known_legacy =
                        probe_auth.is_some_and(|a| a.mode.eq_ignore_ascii_case("legacy"));
                    let auth_required = self.server_requires_login(address, &ep.http_base);
                    let passport_hub_enabled = !known_legacy
                        && !(is_loopback_http && !auth_required)
                        && probe_auth
                            .and_then(|a| a.passport_hub.as_ref())
                            .is_some_and(|ph| ph.enabled);
                    if passport_hub_enabled {
                        if let Some(passport) = self
                            .config
                            .hub_passport
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                            .map(str::to_string)
                        {
                            let locale = UiLocale::from_code(&self.config.locale);
                            let norm_key = normalize_http_base_key(&ep.http_base);
                            let duplicate = self
                                .passport_exchange_in_flight
                                .as_ref()
                                .is_some_and(|(k, at)| {
                                    k == &norm_key && at.elapsed() < Duration::from_secs(10)
                                });
                            if duplicate {
                                self.emit_toast(
                                    locale.tr(
                                        "正在验证通行证，请稍候…",
                                        "Verifying passport, please wait...",
                                    ),
                                    ToastSeverity::Info,
                                    3.0,
                                );
                                return;
                            }
                            self.passport_exchange_in_flight = Some((norm_key, Instant::now()));
                            self.emit_toast(
                                locale.tr("正在验证通行证…", "Verifying passport..."),
                                ToastSeverity::Info,
                                5.0,
                            );
                            let tx = self.web_launcher.bg_tx.clone();
                            let addr_owned = address.to_string();
                            let player_owned = player_name.map(str::to_string);
                            let title_owned = title.map(str::to_string);
                            self.rt.spawn_blocking(move || {
                                let http = HttpClient::with_timeouts(
                                    Duration::from_secs(3),
                                    Duration::from_secs(6),
                                    Duration::from_secs(6),
                                );
                                let res = http
                                    .auth_passport_exchange(&ep, &passport)
                                    .map(|s| (s.key, s.session_token));
                                let _ = tx.send(WebLauncherBgMsg::HubLaunchReady {
                                    address: addr_owned,
                                    player_name: player_owned,
                                    title: title_owned,
                                    result: res,
                                });
                            });
                            return;
                        }
                    }
                    if auth_required {
                        // Plan B: If the user already authenticated on a sibling station sharing
                        // the exact same Community SSO domain/provider, auto-initiate silent SSO
                        // handoff (`action=entry`) directly without popping up the login modal!
                        if let Some(domain_session) =
                            self.find_reusable_sso_domain_session(address, &ep.http_base)
                        {
                            self.pending_launch = Some(PendingLaunch {
                                address: address.to_string(),
                                http_base: ep.http_base.clone(),
                                player_name: player_name.map(str::to_string),
                                title: title.map(str::to_string),
                                in_place: self.launch_opts.is_game_window_mode(),
                            });
                            let locale = UiLocale::from_code(&self.config.locale);
                            let reused_label = if locale.is_zh() {
                                domain_session.label.as_str()
                            } else {
                                domain_session
                                    .label_en
                                    .as_deref()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or(domain_session.label.as_str())
                            };
                            if self.start_desktop_sso_handoff(
                                &ep,
                                address,
                                &domain_session.provider_id,
                                "entry",
                                Some(reused_label),
                            ) {
                                return;
                            }
                        }

                        // Do NOT spawn a second `--game-window` process that will only bounce
                        // back to a duplicate Launcher on `session_expired`: remember PendingLaunch
                        // and open the Sign-In modal directly inside the existing window!
                        self.pending_launch = Some(PendingLaunch {
                            address: address.to_string(),
                            http_base: ep.http_base.clone(),
                            player_name: player_name.map(str::to_string),
                            title: title.map(str::to_string),
                            in_place: self.launch_opts.is_game_window_mode(),
                        });
                        let locale = UiLocale::from_code(&self.config.locale);
                        let notice = locale.tr(
                            "请先登录账号（支持 DMRun 通行证、社区 SSO 或邮箱）后再进入该空间站。",
                            "Please sign in first (DMRun Passport, Community SSO, or Email) before entering this station.",
                        );
                        self.prompt_launcher_login(
                            &ep.http_base,
                            title.unwrap_or(&ep.display_host),
                            notice,
                            false,
                        );
                        return;
                    }
                }
            }
        }
        if self.launch_opts.is_game_window_mode() && self.screen == AppScreen::Launcher {
            if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(address.trim()) {
                self.connect_in_place_from_launcher(ep, address, player_name, session_token, title);
                return;
            }
        }
        self.spawn_game_window(address, player_name, session_token, title);
    }

    pub(super) fn spawn_game_window(
        &mut self,
        address: &str,
        player_name: Option<&str>,
        session_token: Option<&str>,
        title: Option<&str>,
    ) {
        if !self.is_automated_run() {
            self.config.refresh_all_from_default();
        }
        let locale = UiLocale::from_code(&self.config.locale);
        let trimmed = address.trim();
        if trimmed.is_empty() {
            self.emit_toast(
                locale.tr(
                    "请输入有效的服务器地址。",
                    "Please enter a valid server address.",
                ),
                ToastSeverity::Warning,
                4.0,
            );
            return;
        }
        if let Some(persona) = parse_studio_deep_link(trimmed) {
            let ws = self.config.studio_workspace.clone();
            self.handle_open_studio(persona, ws, String::new(), String::new(), false);
            return;
        }
        match parse_address(trimmed) {
            Ok(ParsedAddress::Dmrun(ep)) => {
                let is_loopback_http = is_loopback_http_url(&ep.http_base);
                let known_legacy = self
                    .lookup_server_probe(trimmed, &ep.http_base)
                    .and_then(|p| p.auth_config.as_ref())
                    .is_some_and(|a| a.mode.eq_ignore_ascii_case("legacy"));
                let skip_cached_session = known_legacy
                    || (is_loopback_http && !self.server_requires_login(trimmed, &ep.http_base));
                let name_override = player_name
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let token_override = session_token
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let mut resolved_token: Option<String> = None;
                let save_res = self.mutate_config_persisted(|cfg| {
                    if let Some(name) = name_override.as_ref() {
                        // Do not clobber a user's saved multiplayer name when launching an
                        // ephemeral loopback Live Mapping window with e.g. `Mapper`.
                        if !is_loopback_http || cfg.player_name.trim().is_empty() {
                            cfg.player_name = name.clone();
                        }
                    }
                    cfg.recent_addresses
                        .retain(|a| !a.eq_ignore_ascii_case(trimmed));
                    cfg.recent_addresses.insert(0, trimmed.to_string());
                    cfg.recent_addresses.truncate(12);
                    if let Some(tok) = token_override.as_ref() {
                        cfg.session_tokens.insert(ep.http_base.clone(), tok.clone());
                        resolved_token = Some(tok.clone());
                    } else if !skip_cached_session {
                        resolved_token = cfg
                            .session_tokens
                            .get(&ep.http_base)
                            .or_else(|| cfg.session_tokens.get(ep.http_base.trim_end_matches('/')))
                            .cloned();
                    }
                });
                if let Err(err) = save_res {
                    tracing::warn!("Atomic config save before spawning game window failed: {err}");
                }
                self.push_settings_state();
                let effective_player = name_override
                    .as_deref()
                    .unwrap_or_else(|| self.config.player_name.trim())
                    .to_string();
                let resolved_title = title
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| ep.display_host.clone());

                let exe = match std::env::current_exe() {
                    Ok(p) => p,
                    Err(err) => {
                        self.emit_toast(
                            format!("Failed to locate client binary: {err}"),
                            ToastSeverity::Error,
                            5.0,
                        );
                        return;
                    }
                };
                // Pass any session token strictly over stdin pipe (NEVER via CLI args).
                let pass_stdin = resolved_token.is_some();
                let args = build_game_window_args(
                    trimmed,
                    &resolved_title,
                    &effective_player,
                    &self.launch_opts,
                    pass_stdin,
                );
                let mut cmd = std::process::Command::new(&exe);
                cmd.args(&args);
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    cmd.creation_flags(CREATE_NO_WINDOW);
                }
                if pass_stdin {
                    cmd.stdin(std::process::Stdio::piped());
                } else {
                    cmd.stdin(std::process::Stdio::null());
                }
                cmd.stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());

                match cmd.spawn() {
                    Ok(mut child) => {
                        if pass_stdin {
                            if let Some(mut stdin) = child.stdin.take() {
                                use std::io::Write;
                                let payload = SessionStdinPayload {
                                    session_token: resolved_token,
                                    player_name: Some(effective_player.clone()),
                                    title: Some(resolved_title.clone()),
                                };
                                if let Ok(line) = serde_json::to_string(&payload) {
                                    let _ = writeln!(stdin, "{line}");
                                }
                                // Dropping `stdin` closes the pipe so the child finishes reading immediately.
                            }
                        }
                        self.emit_toast(
                            format!(
                                "{} {resolved_title}",
                                locale.tr("已启动独立游戏窗口：", "Launched game window:")
                            ),
                            ToastSeverity::Success,
                            3.5,
                        );
                        self.web_launcher.dirty = true;
                    }
                    Err(err) => {
                        self.emit_toast(
                            format!(
                                "{} {err}",
                                locale.tr("无法启动游戏窗口：", "Failed to launch game window:")
                            ),
                            ToastSeverity::Error,
                            5.0,
                        );
                    }
                }
            }
            Ok(ParsedAddress::Byond { raw, host, port }) => {
                self.emit_toast(
                    format!(
                        "byond://{host}:{port} ({raw}) — {}",
                        locale.tr(
                            "请先启动 `dmrun bridge` 桥接进程后再连接。",
                            "Start `dmrun bridge` to join BYOND servers via DMRun.",
                        )
                    ),
                    ToastSeverity::Warning,
                    6.0,
                );
            }
            Err(err) => {
                self.emit_toast(err, ToastSeverity::Error, 5.0);
            }
        }
    }

    pub(super) fn spawn_replay_window(&mut self, path: &str, asset_base_url: Option<&str>) {
        let locale = UiLocale::from_code(&self.config.locale);
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(err) => {
                self.emit_toast(
                    format!("Failed to locate client binary: {err}"),
                    ToastSeverity::Error,
                    5.0,
                );
                return;
            }
        };
        let args = build_replay_window_args(path, asset_base_url, &self.launch_opts);
        let mut cmd = std::process::Command::new(&exe);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        match cmd.spawn() {
            Ok(_) => {
                self.emit_toast(
                    locale.tr("已在独立回放窗口中打开回放。", "Opened replay in dedicated window."),
                    ToastSeverity::Success,
                    3.0,
                );
            }
            Err(err) => {
                self.emit_toast(
                    format!(
                        "{} {err}",
                        locale.tr("无法启动回放窗口：", "Failed to launch replay window:")
                    ),
                    ToastSeverity::Error,
                    5.0,
                );
            }
        }
    }

    pub(super) fn spawn_launcher_window(&mut self) {
        let locale = UiLocale::from_code(&self.config.locale);
        if !self.is_automated_run() {
            let _ = self.config.save_window_layout_default();
        }
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(err) => {
                self.emit_toast(
                    format!("Failed to locate client binary: {err}"),
                    ToastSeverity::Error,
                    5.0,
                );
                return;
            }
        };
        let mut cmd = std::process::Command::new(exe);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(all(target_os = "linux", feature = "webview"))]
        {
            if crate::native_webview::linux_gtk::auto_forced_webkit_shm() {
                cmd.env_remove("WEBKIT_DMABUF_RENDERER_FORCE_SHM");
            }
            if crate::native_webview::linux_gtk::auto_disabled_webkit_dmabuf_atlas() {
                cmd.env_remove("WEBKIT_DISABLE_DMABUF_ATLAS");
            }
        }
        cmd.args(launcher_reexec_args(&self.launch_opts))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        if let Err(err) = cmd.spawn() {
            self.emit_toast(
                format!(
                    "{} {err}",
                    locale.tr("无法打开启动器窗口：", "Failed to open Launcher window:")
                ),
                ToastSeverity::Error,
                5.0,
            );
        }
    }
}
