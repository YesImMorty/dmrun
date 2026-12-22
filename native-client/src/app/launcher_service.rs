use super::*;

impl DmrunApp {
    pub(super) fn init_web_launcher_if_needed(&mut self) {
        if self.web_launcher.initialized {
            return;
        }
        self.web_launcher.initialized = true;
        let _ = self
            .web_launcher
            .ensure_local_identity(self.is_automated_run());
        let dir = self.web_launcher.local_dir.clone();
        self.web_launcher.scan_dir(dir);
        self.web_launcher.detected_workspaces = detect_local_workspaces();
        if self.config.studio_workspace.trim().is_empty() {
            if let Some(first) = self.web_launcher.detected_workspaces.first() {
                self.config.studio_workspace = first.path.clone();
            }
        }
        if !self.is_automated_run() {
            self.refresh_directory_async(None);
            self.refresh_hub_auth_config_async();
            self.refresh_studio_async(false);
            if !self.updater_auto_checked && !self.launch_opts.is_game_window_mode() {
                self.trigger_update_check(true);
            }
        }
        self.web_launcher.dirty = true;
    }

    pub(super) fn refresh_hub_auth_config_async(&mut self) {
        let origins = derive_hub_api_origins(&self.config.directory_mirrors);
        let tx = self.web_launcher.bg_tx.clone();
        self.rt.spawn_blocking(move || {
            let result = HttpClient::new().hub_auth_config(&origins);
            let _ = tx.send(WebLauncherBgMsg::HubAuthConfigLoaded { result });
        });
    }

    pub(super) fn refresh_directory_async(&mut self, preferred: Option<&str>) {
        let (request, mirrors) = self
            .web_launcher
            .begin_directory_refresh(&self.config.directory_mirrors, preferred);
        let tx = self.web_launcher.bg_tx.clone();
        self.rt.spawn_blocking(move || {
            let result = fetch_directory_with_fallback(&mirrors);
            let _ = tx.send(WebLauncherBgMsg::Directory { request, result });
        });
    }

    pub(super) fn probe_server_async(&mut self, address: String) {
        let trimmed = address.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let request = self.web_launcher.begin_probe(&trimmed);
        match parse_address(&trimmed) {
            Ok(ParsedAddress::Dmrun(ep)) => {
                let tx = self.web_launcher.bg_tx.clone();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let status_res = http.fetch_status(&ep);
                    let auth_cfg = http.fetch_auth_config(&ep).ok();
                    let byond = auth_cfg
                        .as_ref()
                        .filter(|a| a.byond_native_enabled)
                        .and_then(|a| a.byond_port)
                        .and_then(|port| {
                            let host = url::Url::parse(&ep.http_base)
                                .ok()
                                .and_then(|u| u.host_str().map(str::to_string))?;
                            probe_byond_status(&host, port, Duration::from_secs(3)).ok()
                        });
                    let probe = match status_res {
                        Ok((status, rtt)) => WebServerProbe {
                            online: true,
                            rtt_ms: Some(rtt.as_secs_f32() * 1000.0),
                            error: None,
                            status: Some(status),
                            auth_config: auth_cfg,
                            byond,
                        },
                        Err(err) => WebServerProbe {
                            online: false,
                            rtt_ms: None,
                            error: Some(err),
                            status: None,
                            auth_config: auth_cfg,
                            byond,
                        },
                    };
                    let _ = tx.send(WebLauncherBgMsg::ServerProbe {
                        request,
                        address: trimmed,
                        probe,
                    });
                });
            }
            Ok(ParsedAddress::Byond { host, port, .. }) => {
                let tx = self.web_launcher.bg_tx.clone();
                self.rt.spawn_blocking(move || {
                    let probe = match probe_byond_status(&host, port, Duration::from_secs(3)) {
                        Ok(info) => WebServerProbe {
                            online: true,
                            rtt_ms: Some(info.rtt_ms as f32),
                            error: None,
                            status: None,
                            auth_config: None,
                            byond: Some(info),
                        },
                        Err(err) => WebServerProbe {
                            online: false,
                            rtt_ms: None,
                            error: Some(err),
                            status: None,
                            auth_config: None,
                            byond: None,
                        },
                    };
                    let _ = tx.send(WebLauncherBgMsg::ServerProbe {
                        request,
                        address: trimmed,
                        probe,
                    });
                });
            }
            Err(err) => {
                self.web_launcher.finish_probe(
                    trimmed,
                    request,
                    WebServerProbe {
                        online: false,
                        rtt_ms: None,
                        error: Some(err),
                        status: None,
                        auth_config: None,
                        byond: None,
                    },
                );
            }
        }
    }

    pub(super) fn refresh_studio_async(&mut self, remote: bool) {
        self.web_launcher.detected_workspaces = detect_local_workspaces();
        let ws = self.resolve_studio_workspace("");
        let tx = self.web_launcher.bg_tx.clone();
        self.rt.spawn_blocking(move || {
            let counts = scan_workspace_assets(&ws);
            let _ = tx.send(WebLauncherBgMsg::WorkspaceAssets(counts));
        });

        self.web_launcher.studio_remote_mode = remote;
        let target = if remote {
            let url = self.config.studio_remote_url.trim().to_string();
            if url.is_empty() {
                None
            } else {
                Some((url, self.config.studio_remote_token.trim().to_string()))
            }
        } else {
            self.studio_bridge
                .lock()
                .endpoint()
                .map(|ep| (ep.base_url.clone(), ep.token.clone()))
        };

        if let Some((base_url, token)) = target {
            self.web_launcher.studio_fleet_loading = true;
            self.web_launcher.studio_fleet_error = None;
            let tx2 = self.web_launcher.bg_tx.clone();
            self.rt.spawn_blocking(move || {
                let result = probe_studio_instances(&base_url, &token);
                let _ = tx2.send(WebLauncherBgMsg::StudioInstances { remote, result });
            });
        } else {
            self.web_launcher.studio_fleet_loading = false;
            self.web_launcher.studio_fleet_error = None;
            self.web_launcher.studio_instances.clear();
        }
        self.web_launcher.dirty = true;
    }

    pub(super) fn push_launcher_state(&mut self) {
        let Some(bridge) = self.ui_bridge.as_ref() else {
            return;
        };
        let is_zh = UiLocale::from_code(&self.config.locale).is_zh();
        let servers_json = self.web_launcher.directory_servers_json();
        let mirrors_json: Vec<serde_json::Value> = self
            .web_launcher
            .discovered_mirrors
            .iter()
            .map(|m| {
                serde_json::json!({
                    "url": m.url,
                    "operator": m.operator,
                    "region": m.region,
                    "lastVerifiedMs": m.last_verified_ms,
                })
            })
            .collect();

        let mut probes_map = serde_json::Map::new();
        for (addr, probe) in &self.web_launcher.probes {
            let auth_cfg = probe.auth_config.as_ref().map(|a| {
                let sso = a.sso.as_ref().map(|s| {
                    serde_json::json!({
                        "enabled": s.enabled,
                        "providerId": s.provider_id,
                        "domain": s.domain,
                        "entryUrl": s.entry_url,
                        "loginUrl": s.login_url,
                        "label": s.label,
                        "labelEn": s.label_en,
                    })
                });
                let passport_hub = a.passport_hub.as_ref().map(|p| {
                    serde_json::json!({
                        "enabled": p.enabled,
                        "issuer": p.issuer,
                        "url": p.url,
                    })
                });
                serde_json::json!({
                    "mode": a.mode,
                    "pubkeyAuth": a.pubkey_auth,
                    "allowGuest": a.allow_guest,
                    "mailEnabled": a.mail_enabled,
                    "mailAvailable": a.mail_available,
                    "byondNativeEnabled": a.byond_native_enabled,
                    "byondPort": a.byond_port,
                    "sso": sso,
                    "passportHub": passport_hub,
                })
            });
            let byond = probe.byond.as_ref().map(|b| {
                serde_json::json!({
                    "version": b.version,
                    "players": b.players,
                    "mode": b.mode,
                    "rttMs": b.rtt_ms,
                })
            });
            let mut obj = serde_json::json!({
                "online": probe.online,
                "rttMs": probe.rtt_ms,
                "error": probe.error,
                "authConfig": auth_cfg,
                "byond": byond,
            });
            probe.append_status(&mut obj);
            let trimmed = addr.trim_end_matches('/');
            if !trimmed.is_empty() && trimmed != addr.as_str() {
                probes_map.insert(trimmed.to_string(), obj.clone());
            }
            probes_map.insert(addr.clone(), obj);
        }

        let mut sessions_map = serde_json::Map::new();
        for (base, tok) in &self.config.session_tokens {
            if !tok.trim().is_empty() {
                sessions_map.insert(base.clone(), serde_json::Value::Bool(true));
                let trimmed = base.trim_end_matches('/');
                if !trimmed.is_empty() && trimmed != base.as_str() {
                    sessions_map.insert(trimmed.to_string(), serde_json::Value::Bool(true));
                }
            }
        }

        let sso_pending = self
            .web_launcher
            .sso
            .as_ref()
            .map(|(addr, provider_id, _)| {
                serde_json::json!({
                    "address": addr,
                    "providerId": provider_id,
                })
            });

        let hub_account = self
            .config
            .hub_passport
            .as_deref()
            .and_then(decode_hub_passport_summary)
            .map(|s| {
                serde_json::json!({
                    "sub": s.sub,
                    "key": s.key,
                    "ckey": s.ckey,
                    "email": s.email,
                    "emailVerified": s.email_verified,
                    "byondCkey": s.byond_ckey,
                    "byondDisplayKey": s.byond_display_key,
                    "byondVerified": s.byond_verified,
                    "hasDmrunAccount": s.has_dmrun_account,
                    "hasPassword": s.has_password,
                    "exp": s.exp,
                })
            });

        let hub_setup_pending = self.web_launcher.hub_setup_pending.as_ref().map(|p| {
            serde_json::json!({
                "setupToken": p.setup_token,
                "email": p.email,
                "hasPassword": p.has_password,
                "hubOrigin": p.hub_origin,
                "address": p.target_address,
            })
        });

        let hub_byond_pending = self.web_launcher.hub_byond_pending.as_ref().map(|p| {
            serde_json::json!({
                "sessionId": p.session_id,
                "mode": p.mode,
                "byondUrl": p.byond_url,
                "hubOrigin": p.hub_origin,
                "address": p.target_address,
            })
        });

        let hub_external_providers: Vec<serde_json::Value> = self
            .web_launcher
            .hub_external_providers
            .iter()
            .map(|p| {
                serde_json::json!({
                    "id": p.id,
                    "label": p.label,
                    "labelEn": p.label_en,
                    "protocol": p.protocol,
                    "iconUrl": p.icon_url,
                })
            })
            .collect();

        let hub_external_pending = self.web_launcher.hub_external_pending.as_ref().map(|p| {
            serde_json::json!({
                "sessionId": p.session_id,
                "providerId": p.provider_id,
                "mode": p.mode,
                "authorizeUrl": p.authorize_url,
                "hubOrigin": p.hub_origin,
                "address": p.target_address,
            })
        });

        let sso_domains: Vec<serde_json::Value> = self
            .config
            .sso_domain_sessions
            .values()
            .map(|d| {
                serde_json::json!({
                    "domainKey": d.domain_key,
                    "providerId": d.provider_id,
                    "label": d.label,
                    "labelEn": d.label_en,
                    "key": d.key,
                    "ckey": d.ckey,
                    "lastVerifiedAt": d.last_verified_at,
                    "stations": d.stations,
                })
            })
            .collect();

        let local_entries: Vec<serde_json::Value> = self
            .web_launcher
            .local_entries
            .iter()
            .map(|(name, path, is_dir)| {
                serde_json::json!({
                    "name": name,
                    "path": path,
                    "isDir": is_dir,
                })
            })
            .collect();
        let running_dme = self.web_launcher.running_dme.as_ref().map(|r| {
            serde_json::json!({
                "path": r.path,
                "httpUrl": r.http_url,
                "pid": r.pid,
            })
        });

        let studio_avail = probe_studio_availability();
        let detected_ws: Vec<serde_json::Value> = self
            .web_launcher
            .detected_workspaces
            .iter()
            .map(|w| {
                serde_json::json!({
                    "label": w.label,
                    "path": w.path,
                    "hasDme": w.has_dme,
                })
            })
            .collect();
        let instances_json: Vec<serde_json::Value> = self
            .web_launcher
            .studio_instances
            .iter()
            .map(|i| {
                serde_json::json!({
                    "id": i.id,
                    "name": i.name,
                    "state": i.state,
                    "online": i.online,
                    "branch": i.branch,
                    "commit": i.commit,
                    "players": i.players,
                    "httpPort": i.http_port,
                    "connectUrl": i.connect_url,
                    "pendingDeploy": i.pending_deploy,
                    "activeTestMerges": i.active_test_merges,
                })
            })
            .collect();

        let mut payload = serde_json::json!({
            "t": "launcher_state",
            "version": env!("CARGO_PKG_VERSION"),
            "presetBrand": {
                "name": self.config.preset_brand.name,
                "tagline": self.config.preset_brand.tagline,
                "heroBanner": self.config.preset_brand.hero_banner,
            },
            "favorites": self.config.favorites,
            "recentAddresses": self.config.recent_addresses,
            "directory": {
                "loading": self.web_launcher.directory_loading,
                "activeMirror": self.web_launcher.directory_active_mirror,
                "error": self.web_launcher.directory_error,
                "servers": servers_json,
                "discoveredMirrors": mirrors_json,
            },
            "probes": probes_map,
            "sessions": sessions_map,
            "ssoPending": sso_pending,
            "ssoDomains": sso_domains,
            "hubAccount": hub_account,
            "hubSetupPending": hub_setup_pending,
            "hubByondPending": hub_byond_pending,
            "hubExternalProviders": hub_external_providers,
            "hubExternalPending": hub_external_pending,
            "localIdentityFingerprint": self.web_launcher.local_identity.as_ref().map(|id| id.fingerprint()),
            "local": {
                "dir": self.web_launcher.local_dir.display().to_string(),
                "entries": local_entries,
                "error": self.web_launcher.local_error,
                "runningDme": running_dme,
            },
            "studio": {
                "workspace": self.config.studio_workspace,
                "remoteUrl": self.config.studio_remote_url,
                "remoteTokenSet": !self.config.studio_remote_token.trim().is_empty(),
                "detectedWorkspaces": detected_ws,
                "assetCounts": {
                    "dmi": self.web_launcher.workspace_assets.dmi_files,
                    "dmm": self.web_launcher.workspace_assets.dmm_files,
                    "dme": self.web_launcher.workspace_assets.dme_files,
                    "gags": self.web_launcher.workspace_assets.gags_json_files,
                    "truncated": self.web_launcher.workspace_assets.truncated,
                },
                "ready": studio_avail.ready,
                "engineAvailable": studio_avail.engine_ready,
                "enginePath": studio_avail.engine_path,
                "studioDistAvailable": studio_avail.web_ready,
                "webDir": studio_avail.web_dir,
                "availabilityMessage": studio_avail.friendly_error(is_zh),
                "vscodeExtPath": discover_vscode_extension_path().map(|p| p.display().to_string()),
                "fleet": {
                    "remote": self.web_launcher.studio_remote_mode,
                    "loading": self.web_launcher.studio_fleet_loading,
                    "error": self.web_launcher.studio_fleet_error,
                    "instances": instances_json,
                },
            },
        });
        if let Some((target, path, seq)) = self.web_launcher.last_picked_path.as_ref() {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert(
                    "pickedPath".to_string(),
                    serde_json::json!({
                        "target": target,
                        "path": path,
                        "seq": seq,
                    }),
                );
            }
        }
        if let Some(tab) = self.initial_launcher_tab.clone() {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("initialTab".to_string(), serde_json::Value::String(tab));
            }
            if bridge.is_shell_ready() {
                self.initial_launcher_tab = None;
            }
        }
        bridge.send_launcher_state(&payload);
        self.web_launcher.dirty = false;
    }

    pub(super) fn poll_web_launcher_bg(&mut self) {
        self.web_launcher.poll_running_dme();

        if let Some(quit_at) = self.updater_quit_at {
            if Instant::now() >= quit_at {
                self.updater_quit_at = None;
                self.updater_exiting = true;
                self.pending_quit = true;
            }
        }

        // Fallback trigger for `dmrun://studio` deep links in legacy winit mode without UiBridge.
        if self.ui_bridge.is_none() && !self.is_automated_run() {
            if let Some(persona) = self.pending_studio_deep_link.take() {
                let ws = self.config.studio_workspace.clone();
                self.handle_open_studio(persona, ws, String::new(), String::new(), true);
            }
        }

        // Poll pending desktop SSO callback listener.
        let sso_callback = if let Some((_, _, listener)) = self.web_launcher.sso.as_ref() {
            match listener.receiver.try_recv() {
                Ok(cb) => Some(Ok(cb)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            }
        } else {
            None
        };
        if let Some(res) = sso_callback {
            let (addr, provider_id, _) = self.web_launcher.sso.take().expect("sso checked");
            let locale = UiLocale::from_code(&self.config.locale);
            match res {
                Ok(cb) => {
                    // Plan A: Hub External Community SSO callback delivering a global `dmrp1.*` Passport!
                    let passport_candidate = cb
                        .passport
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| s.starts_with("dmrp1."))
                        .or_else(|| {
                            (cb.kind.as_deref() == Some("hub_passport"))
                                .then_some(cb.token.trim())
                                .filter(|s| s.starts_with("dmrp1."))
                        })
                        .map(str::to_string);
                    if let Some(passport_trimmed) = passport_candidate {
                        self.web_launcher.cancel_hub_external_pending();
                        let decoded = decode_hub_passport_summary(&passport_trimmed);
                        let key_trimmed = decoded
                            .as_ref()
                            .map(|d| d.key.clone())
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| cb.key.trim().to_string());
                        let _ = self.mutate_config_persisted(|cfg| {
                            cfg.hub_passport = Some(passport_trimmed.clone());
                            if !key_trimmed.is_empty()
                                && (cfg.player_name.trim().is_empty()
                                    || cfg.player_name.trim().eq_ignore_ascii_case("Spaceman"))
                            {
                                cfg.player_name = key_trimmed.clone();
                            }
                        });
                        let ok_msg = format!(
                            "{} {}",
                            locale.tr(
                                "DMRun 全局通行证登录成功：",
                                "Signed in to DMRun Passport as:"
                            ),
                            if !key_trimmed.is_empty() {
                                key_trimmed.as_str()
                            } else {
                                self.config.player_name.as_str()
                            }
                        );
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&addr, &ok_msg, false, None);
                        }
                        self.emit_toast(ok_msg, ToastSeverity::Success, 4.0);
                        self.push_settings_state();
                        self.web_launcher.dirty = true;
                        self.push_launcher_state();

                        let exchange_target = if !addr.trim().is_empty() {
                            addr.trim().to_string()
                        } else if let Some(pending) = self.pending_launch.as_ref() {
                            pending.http_base.clone()
                        } else {
                            String::new()
                        };
                        if !exchange_target.is_empty() {
                            if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&exchange_target) {
                                let explicitly_disabled = self
                                    .lookup_server_probe(&exchange_target, &ep.http_base)
                                    .and_then(|p| p.auth_config.as_ref())
                                    .is_some_and(|a| {
                                        !a.passport_hub.as_ref().is_some_and(|ph| ph.enabled)
                                    });
                                if !explicitly_disabled {
                                    let tx = self.web_launcher.bg_tx.clone();
                                    let addr_clone = exchange_target;
                                    let passport_clone = passport_trimmed.clone();
                                    self.rt.spawn_blocking(move || {
                                        let http = HttpClient::new();
                                        let res = http
                                            .auth_passport_exchange(&ep, &passport_clone)
                                            .map(|s| (s.key, s.session_token));
                                        let _ = tx.send(WebLauncherBgMsg::HubPassportExchanged {
                                            address: addr_clone,
                                            result: res,
                                        });
                                    });
                                }
                            }
                        }
                        self.web_launcher.dirty = true;
                    } else {
                        let raw_base = if !cb.server_address.trim().is_empty() {
                            cb.server_address.trim()
                        } else {
                            addr.trim()
                        };
                        let base = match parse_address(raw_base) {
                            Ok(ParsedAddress::Dmrun(ep)) => ep.http_base,
                            _ => raw_base.to_string(),
                        };
                        let token = cb.token.trim().to_string();
                        let key = cb.key.trim().to_string();
                        let ckey = cb.ckey.trim().to_string();
                        // Plan B: Record verified Community SSO domain session so sibling servers
                        // under the same SSO provider/origin can auto-reuse without popping up login.
                        let domain_meta =
                            self.resolve_sso_domain_for_server(&addr, &base, &provider_id);
                        let norm_station = normalize_http_base_key(&base);
                        let verified_now = now_unix_secs();
                        let _ = self.mutate_config_persisted(|cfg| {
                            if !token.is_empty() {
                                cfg.session_tokens.insert(base.clone(), token.clone());
                            }
                            if !key.is_empty() {
                                cfg.player_name = key.clone();
                            }
                            if !token.is_empty() {
                                if let Some((domain_key, pid, label, label_en)) = domain_meta {
                                    let entry = cfg
                                        .sso_domain_sessions
                                        .entry(domain_key.clone())
                                        .or_insert_with(|| SsoDomainSession {
                                            domain_key: domain_key.clone(),
                                            provider_id: pid.clone(),
                                            label: label.clone(),
                                            label_en: label_en.clone(),
                                            key: String::new(),
                                            ckey: String::new(),
                                            last_verified_at: verified_now,
                                            stations: Vec::new(),
                                        });
                                    entry.provider_id = pid;
                                    if !label.is_empty() {
                                        entry.label = label;
                                    }
                                    if label_en.is_some() {
                                        entry.label_en = label_en;
                                    }
                                    if !key.is_empty() {
                                        entry.key = key.clone();
                                    }
                                    if !ckey.is_empty() {
                                        entry.ckey = ckey.clone();
                                    }
                                    entry.last_verified_at = verified_now;
                                    if !norm_station.is_empty()
                                        && !entry
                                            .stations
                                            .iter()
                                            .any(|s| s.eq_ignore_ascii_case(&norm_station))
                                    {
                                        entry.stations.push(norm_station.clone());
                                    }
                                }
                            }
                        });
                        let msg = format!(
                            "{} {}",
                            locale.tr("登录成功：", "Signed in as:"),
                            self.config.player_name
                        );
                        self.push_settings_state();
                        self.web_launcher.dirty = true;
                        self.push_launcher_state();
                        let effective_player = if !key.is_empty() {
                            key.clone()
                        } else {
                            self.config.player_name.clone()
                        };
                        let resumed = !token.is_empty()
                            && self.complete_pending_launch_if_matching(
                                &base,
                                &effective_player,
                                &token,
                                &msg,
                            );
                        if !resumed {
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                if !token.is_empty() {
                                    bridge.send_launcher_auth_success_close(&addr, &msg);
                                } else {
                                    bridge.send_launcher_auth_feedback(&addr, &msg, false, None);
                                }
                            }
                            self.toasts.push(msg, ToastSeverity::Success, 4.0);
                        }
                    }
                }
                Err(()) => {
                    let msg = locale
                        .tr(
                            "浏览器登录回调已超时或取消。",
                            "Browser sign-in timed out or was cancelled.",
                        )
                        .to_string();
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&addr, &msg, true, None);
                    }
                }
            }
            self.web_launcher.dirty = true;
        }

        while let Ok(msg) = self.web_launcher.bg_rx.try_recv() {
            let locale = UiLocale::from_code(&self.config.locale);
            match msg {
                WebLauncherBgMsg::Directory { request, result } => {
                    self.web_launcher.finish_directory_refresh(request, result);
                }
                WebLauncherBgMsg::ServerProbe {
                    request,
                    address,
                    probe,
                } => self.web_launcher.finish_probe(address, request, probe),
                WebLauncherBgMsg::LaunchPreflight {
                    address,
                    http_base,
                    player_name,
                    title,
                    auth_config,
                    reachable,
                } => {
                    let norm_key = normalize_http_base_key(&http_base);
                    if self
                        .launch_preflight_in_flight
                        .as_ref()
                        .is_some_and(|(k, _)| k == &norm_key)
                    {
                        self.launch_preflight_in_flight = None;
                    }
                    let is_loopback_probe = is_loopback_http_url(&http_base);
                    if let Some(existing) = self.web_launcher.probes.get_mut(&http_base) {
                        if is_loopback_probe {
                            existing.online = reachable;
                            existing.auth_config = auth_config;
                            self.web_launcher.dirty = true;
                        } else if existing.auth_config.is_none() && auth_config.is_some() {
                            existing.auth_config = auth_config;
                            self.web_launcher.dirty = true;
                        }
                    } else {
                        self.web_launcher.probes.insert(
                            http_base.clone(),
                            WebServerProbe {
                                online: reachable,
                                rtt_ms: None,
                                error: None,
                                status: None,
                                auth_config,
                                byond: None,
                            },
                        );
                        self.web_launcher.dirty = true;
                    }
                    if self.web_launcher.dirty {
                        self.push_launcher_state();
                    }
                    self.launch_game_with_hub_passport_inner(
                        &address,
                        player_name.as_deref(),
                        None,
                        title.as_deref(),
                        false,
                    );
                }
                WebLauncherBgMsg::PathPicked {
                    target,
                    port,
                    lenient,
                    result,
                } => match result {
                    Ok(None) => {}
                    Err(err) => {
                        self.emit_toast(err, ToastSeverity::Warning, 5.0);
                    }
                    Ok(Some(picked_path)) => {
                        let picked_str = picked_path.display().to_string();
                        self.web_launcher.picked_path_seq =
                            self.web_launcher.picked_path_seq.wrapping_add(1).max(1);
                        let seq = self.web_launcher.picked_path_seq;
                        match target.as_str() {
                            "studio_workspace" => {
                                let ws_clone = picked_str.clone();
                                let _ = self.mutate_config_persisted(|cfg| {
                                    cfg.studio_workspace = ws_clone;
                                });
                                self.web_launcher.last_picked_path =
                                    Some((target, picked_str, seq));
                                self.refresh_studio_async(false);
                                self.push_launcher_state();
                            }
                            "local_dir" => {
                                self.web_launcher.scan_dir(picked_path);
                                self.web_launcher.last_picked_path =
                                    Some((target, picked_str, seq));
                                self.push_launcher_state();
                            }
                            "local_dme" => {
                                if let Some(parent) = picked_path.parent() {
                                    self.web_launcher.scan_dir(parent.to_path_buf());
                                }
                                self.web_launcher.last_picked_path =
                                    Some((target, picked_str.clone(), seq));
                                self.start_local_dme(&picked_str, port, lenient, &[]);
                                self.push_launcher_state();
                            }
                            _ => {}
                        }
                    }
                },
                WebLauncherBgMsg::AuthDone { address, result } => match result {
                    Ok((key, token)) => {
                        let ep_base = parse_address(&address).ok().and_then(|p| match p {
                            ParsedAddress::Dmrun(ep) => Some(ep.http_base),
                            _ => None,
                        });
                        let token_trimmed = token.trim().to_string();
                        let key_trimmed = key.trim().to_string();
                        let _ = self.mutate_config_persisted(|cfg| {
                            if let Some(base) = ep_base.as_ref() {
                                if !token_trimmed.is_empty() {
                                    cfg.session_tokens
                                        .insert(base.clone(), token_trimmed.clone());
                                }
                            }
                            if !key_trimmed.is_empty() {
                                cfg.player_name = key_trimmed.clone();
                            }
                        });
                        let ok_msg = format!(
                            "{} {}",
                            locale.tr("认证成功：", "Authenticated as:"),
                            self.config.player_name
                        );
                        self.push_settings_state();
                        self.web_launcher.dirty = true;
                        self.push_launcher_state();
                        let auth_base = ep_base.as_deref().unwrap_or(&address);
                        let effective_player = if !key_trimmed.is_empty() {
                            key_trimmed.clone()
                        } else {
                            self.config.player_name.clone()
                        };
                        let resumed = !token_trimmed.is_empty()
                            && self.complete_pending_launch_if_matching(
                                auth_base,
                                &effective_player,
                                &token_trimmed,
                                &ok_msg,
                            );
                        if !resumed {
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                if !token_trimmed.is_empty() {
                                    bridge.send_launcher_auth_success_close(&address, &ok_msg);
                                } else {
                                    bridge.send_launcher_auth_feedback(
                                        &address, &ok_msg, false, None,
                                    );
                                }
                            }
                            self.toasts.push(ok_msg, ToastSeverity::Success, 4.0);
                        }
                    }
                    Err(err) => {
                        let nice = crate::ui::launcher::localize_launcher_auth_error(locale, &err);
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &nice, true, None);
                        }
                        self.emit_toast(nice, ToastSeverity::Error, 5.0);
                    }
                },
                WebLauncherBgMsg::CodeSent { address, result } => match result {
                    Ok(()) => {
                        let msg = locale
                            .tr(
                                "验证码已发送至邮箱。",
                                "Verification code sent to your email.",
                            )
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, false, Some(60));
                        }
                        self.emit_toast(msg, ToastSeverity::Success, 4.0);
                    }
                    Err(err) => {
                        let nice = crate::ui::launcher::localize_launcher_auth_error(locale, &err);
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &nice, true, None);
                        }
                        self.emit_toast(nice, ToastSeverity::Error, 5.0);
                    }
                },
                WebLauncherBgMsg::PasswordReset { address, result } => match result {
                    Ok(()) => {
                        let msg = locale
                            .tr(
                                "密码已重置，请使用新密码登录。",
                                "Password reset; you can sign in now.",
                            )
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, false, None);
                        }
                        self.emit_toast(msg, ToastSeverity::Success, 4.0);
                    }
                    Err(err) => {
                        let nice = crate::ui::launcher::localize_launcher_auth_error(locale, &err);
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &nice, true, None);
                        }
                        self.emit_toast(nice, ToastSeverity::Error, 5.0);
                    }
                },
                WebLauncherBgMsg::HubByondStarted {
                    target_address,
                    cancel,
                    result,
                } => {
                    if cancel.load(Ordering::SeqCst) {
                        continue;
                    }
                    if self
                        .web_launcher
                        .hub_byond_starting_cancel
                        .as_ref()
                        .is_some_and(|c| Arc::ptr_eq(c, &cancel))
                    {
                        self.web_launcher.hub_byond_starting_cancel = None;
                    }
                    match result {
                        Ok(started) => {
                            if !self.is_automated_run() {
                                if let Err(err) = Self::open_external_url(&started.byond_url) {
                                    tracing::warn!(
                                        "open_external_url({}) failed: {err}",
                                        started.byond_url
                                    );
                                }
                            }
                            self.web_launcher.hub_byond_pending = Some(HubByondPendingState {
                                hub_origin: started.hub_origin,
                                session_id: started.session_id,
                                mode: started.mode,
                                byond_url: started.byond_url,
                                target_address: target_address.clone(),
                                cancel,
                            });
                            let msg = locale
                                .tr(
                                    "已唤起 BYOND DreamSeeker，请在客户端中完成验证…",
                                    "Launched BYOND DreamSeeker; waiting for verification...",
                                )
                                .to_string();
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &msg,
                                    false,
                                    None,
                                );
                            }
                            self.emit_toast(msg, ToastSeverity::Info, 5.0);
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                        }
                        Err(err) => {
                            let nice = localize_auth_error(locale, &err);
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &nice,
                                    true,
                                    None,
                                );
                            }
                            self.emit_toast(nice, ToastSeverity::Error, 5.0);
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                        }
                    }
                }
                WebLauncherBgMsg::HubAuthConfigLoaded { result } => {
                    if let Ok(cfg) = result {
                        if self.web_launcher.hub_external_providers != cfg.external_providers {
                            self.web_launcher.hub_external_providers = cfg.external_providers;
                            self.web_launcher.dirty = true;
                        }
                    }
                }
                WebLauncherBgMsg::HubExternalStarted {
                    target_address,
                    provider_id,
                    cancel,
                    result,
                } => {
                    if cancel.load(Ordering::SeqCst) {
                        continue;
                    }
                    if self
                        .web_launcher
                        .hub_external_starting_cancel
                        .as_ref()
                        .is_some_and(|c| Arc::ptr_eq(c, &cancel))
                    {
                        self.web_launcher.hub_external_starting_cancel = None;
                    }
                    match result {
                        Ok(started) => {
                            let browser_err = if !self.is_automated_run() {
                                Self::open_external_url(&started.authorize_url).err()
                            } else {
                                None
                            };
                            self.web_launcher.hub_external_pending =
                                Some(HubExternalPendingState {
                                    hub_origin: started.hub_origin,
                                    session_id: started.session_id,
                                    provider_id: started.provider_id,
                                    mode: started.mode,
                                    authorize_url: started.authorize_url,
                                    target_address: target_address.clone(),
                                    cancel,
                                });
                            let (msg, is_err) = if let Some(err) = browser_err {
                                tracing::warn!(
                                    "open_external_url failed for Hub external auth: {err}"
                                );
                                (
                                    format!(
                                        "{} {err}",
                                        locale.tr(
                                            "无法打开系统浏览器完成登录：",
                                            "Failed to open system browser for sign-in:",
                                        )
                                    ),
                                    true,
                                )
                            } else {
                                (
                                    locale
                                        .tr(
                                            "已在浏览器打开社区通行证认证页，完成后将自动签发 DMRun 全局通行证…",
                                            "Opened community sign-in page in browser; waiting for DMRun Passport...",
                                        )
                                        .to_string(),
                                    false,
                                )
                            };
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &msg,
                                    is_err,
                                    None,
                                );
                            }
                            self.emit_toast(
                                msg,
                                if is_err {
                                    ToastSeverity::Error
                                } else {
                                    ToastSeverity::Info
                                },
                                if is_err { 6.0 } else { 5.0 },
                            );
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                        }
                        Err(err) => {
                            if let Some((_, pid, mut listener)) = self.web_launcher.sso.take() {
                                if pid == format!("hub_ext:{provider_id}") {
                                    listener.cancel();
                                } else {
                                    self.web_launcher.sso =
                                        Some((target_address.clone(), pid, listener));
                                }
                            }
                            let nice = localize_auth_error(locale, &err);
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &nice,
                                    true,
                                    None,
                                );
                            }
                            self.emit_toast(nice, ToastSeverity::Error, 5.0);
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                        }
                    }
                }
                WebLauncherBgMsg::PassportSilentReauth {
                    ep,
                    address,
                    player_name,
                    title,
                    friendly_err,
                    result,
                } => match result {
                    Ok((key, token)) if !token.trim().is_empty() => {
                        let tok = token.trim().to_string();
                        let k = key.trim().to_string();
                        let base_key = ep.http_base.clone();
                        let _ = self.mutate_config_persisted(|cfg| {
                            cfg.session_tokens.insert(base_key.clone(), tok.clone());
                            if !k.is_empty() {
                                cfg.player_name = k.clone();
                            }
                        });
                        let effective_player = if !k.is_empty() {
                            k
                        } else {
                            player_name
                                .filter(|p| !p.trim().is_empty())
                                .unwrap_or_else(|| self.config.player_name.clone())
                        };
                        let resolved_title = title
                            .filter(|t| !t.trim().is_empty())
                            .unwrap_or_else(|| ep.display_host.clone());
                        let msg = locale.tr(
                            "已使用 DMRun 全局通行证自动续期会话，正在重连…",
                            "Session renewed automatically via DMRun Passport — reconnecting...",
                        );
                        self.toasts
                            .push(msg.to_string(), ToastSeverity::Success, 3.5);
                        self.connect(ep, effective_player, Some(tok), resolved_title);
                    }
                    _ => {
                        let station_label = title
                            .clone()
                            .filter(|t| !t.trim().is_empty())
                            .unwrap_or_else(|| ep.display_host.clone());
                        self.pending_launch = Some(PendingLaunch {
                            address,
                            http_base: ep.http_base.clone(),
                            player_name,
                            title: Some(station_label.clone()),
                            in_place: true,
                        });
                        self.disconnect();
                        if self
                            .lookup_server_probe(&ep.http_base, &ep.http_base)
                            .is_none()
                        {
                            self.probe_server_async(ep.http_base.clone());
                        }
                        self.prompt_launcher_login(
                            &ep.http_base,
                            &station_label,
                            &friendly_err,
                            true,
                        );
                    }
                },
                WebLauncherBgMsg::HubEmailOtpDone {
                    target_address,
                    result,
                } => match result {
                    Ok(HubEmailOtpResult::NeedsUsername {
                        setup_token,
                        email,
                        has_password,
                        hub_origin,
                    }) => {
                        self.web_launcher.hub_setup_pending = Some(HubSetupPendingState {
                            setup_token,
                            email,
                            has_password,
                            hub_origin,
                            target_address: target_address.clone(),
                        });
                        let msg = locale
                            .tr(
                                "邮箱已验证，请设置你的游戏名。",
                                "Email verified. Choose your game name to continue.",
                            )
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&target_address, &msg, false, None);
                        }
                        self.web_launcher.dirty = true;
                        self.push_launcher_state();
                    }
                    Ok(HubEmailOtpResult::Authenticated(res)) => {
                        self.web_launcher.hub_setup_pending = None;
                        let _ = self.web_launcher.bg_tx.send(WebLauncherBgMsg::HubPassportDone {
                            action: "hub_email_otp".to_string(),
                            target_address,
                            session_id: None,
                            result: Ok(res),
                        });
                    }
                    Err(err) => {
                        let nice = localize_auth_error(locale, &err);
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&target_address, &nice, true, None);
                        }
                        self.emit_toast(nice, ToastSeverity::Error, 5.0);
                    }
                },
                WebLauncherBgMsg::HubPassportDone {
                    action,
                    target_address,
                    session_id,
                    result,
                } => {
                    if let Some(sid) = session_id.as_deref() {
                        let matches_byond = self
                            .web_launcher
                            .hub_byond_pending
                            .as_ref()
                            .is_some_and(|p| p.session_id == sid);
                        let matches_external = self
                            .web_launcher
                            .hub_external_pending
                            .as_ref()
                            .is_some_and(|p| p.session_id == sid);
                        if !matches_byond && !matches_external {
                            continue;
                        }
                        if matches_byond {
                            self.web_launcher.hub_byond_pending = None;
                        }
                        if matches_external {
                            self.web_launcher.hub_external_pending = None;
                            if let Some((_, pid, mut listener)) = self.web_launcher.sso.take() {
                                if pid.starts_with("hub_ext:") {
                                    listener.cancel();
                                } else {
                                    self.web_launcher.sso =
                                        Some((target_address.clone(), pid, listener));
                                }
                            }
                        }
                    } else if result.is_ok() {
                        self.web_launcher.cancel_hub_byond_pending();
                        self.web_launcher.cancel_hub_external_pending();
                    }
                    match result {
                        Ok(res) => {
                            self.web_launcher.hub_setup_pending = None;
                            let passport_trimmed = res.passport.trim().to_string();
                            let key_trimmed = res.key.trim().to_string();
                            let _ = self.mutate_config_persisted(|cfg| {
                                if !passport_trimmed.is_empty() {
                                    cfg.hub_passport = Some(passport_trimmed.clone());
                                }
                                if !key_trimmed.is_empty()
                                    && (cfg.player_name.trim().is_empty()
                                        || cfg.player_name.trim().eq_ignore_ascii_case("Spaceman"))
                                {
                                    cfg.player_name = key_trimmed.clone();
                                }
                            });
                            let label_identity = if action == "hub_bind_dmrun" {
                                res.email
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(key_trimmed.as_str())
                            } else if action == "hub_byond_link" {
                                res.byond_ckey
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(key_trimmed.as_str())
                            } else if !key_trimmed.is_empty() {
                                key_trimmed.as_str()
                            } else {
                                self.config.player_name.as_str()
                            };
                            let ok_msg = match action.as_str() {
                                "hub_bind_dmrun" => format!(
                                    "{} {label_identity}",
                                    locale.tr("已绑定 DMRun 账号：", "Bound DMRun account:")
                                ),
                                "hub_byond_link" => format!(
                                    "{} {label_identity}",
                                    locale.tr("已绑定 BYOND 账号：", "Linked BYOND account:")
                                ),
                                "hub_set_password" => locale
                                    .tr(
                                        "密码已保存，后续也可使用邮箱和密码登录。",
                                        "Password saved. You can also sign in with email and password.",
                                    )
                                    .to_string(),
                                _ => format!(
                                    "{} {label_identity}",
                                    locale
                                        .tr("DMRun Hub 登录成功：", "Signed in to DMRun Hub as:",)
                                ),
                            };
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &ok_msg,
                                    false,
                                    None,
                                );
                            }
                            self.emit_toast(ok_msg, ToastSeverity::Success, 4.0);
                            self.push_settings_state();
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();

                            // Best-effort automatic exchange against `target_address` (or active `pending_launch`)
                            // so BYOND One-Click / Hub Email sign-in flows straight into the pending game launch!
                            let exchange_target = if !target_address.trim().is_empty() {
                                target_address.trim().to_string()
                            } else if let Some(pending) = self.pending_launch.as_ref() {
                                pending.http_base.clone()
                            } else {
                                String::new()
                            };
                            if action != "hub_set_password"
                                && !exchange_target.is_empty()
                                && !passport_trimmed.is_empty()
                            {
                                if let Ok(ParsedAddress::Dmrun(ep)) =
                                    parse_address(&exchange_target)
                                {
                                    let explicitly_disabled = self
                                        .lookup_server_probe(&exchange_target, &ep.http_base)
                                        .and_then(|p| p.auth_config.as_ref())
                                        .is_some_and(|a| {
                                            !a.passport_hub.as_ref().is_some_and(|ph| ph.enabled)
                                        });
                                    if !explicitly_disabled {
                                        let tx = self.web_launcher.bg_tx.clone();
                                        let addr_clone = exchange_target;
                                        let passport_clone = passport_trimmed.clone();
                                        self.rt.spawn_blocking(move || {
                                            let http = HttpClient::new();
                                            let res = http
                                                .auth_passport_exchange(&ep, &passport_clone)
                                                .map(|s| (s.key, s.session_token));
                                            let _ =
                                                tx.send(WebLauncherBgMsg::HubPassportExchanged {
                                                    address: addr_clone,
                                                    result: res,
                                                });
                                        });
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            let nice = if err == "byond_session_expired" {
                                locale
                                    .tr(
                                        "BYOND 验证会话已过期，请重新发起或改用 8 位验证码。",
                                        "BYOND verification session expired. Please retry or use the 8-character code.",
                                    )
                                    .to_string()
                            } else {
                                localize_auth_error(locale, &err)
                            };
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(
                                    &target_address,
                                    &nice,
                                    true,
                                    None,
                                );
                            }
                            self.emit_toast(nice, ToastSeverity::Error, 5.0);
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                        }
                    }
                }
                WebLauncherBgMsg::HubCodeSent {
                    target_address,
                    result,
                } => match result {
                    Ok(cooldown) => {
                        let msg = locale
                            .tr(
                                "验证码已发送至邮箱。",
                                "Verification code sent to your email.",
                            )
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(
                                &target_address,
                                &msg,
                                false,
                                Some(cooldown),
                            );
                        }
                        self.emit_toast(msg, ToastSeverity::Success, 4.0);
                    }
                    Err(err) => {
                        let nice = localize_auth_error(locale, &err);
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&target_address, &nice, true, None);
                        }
                        self.emit_toast(nice, ToastSeverity::Error, 5.0);
                    }
                },
                WebLauncherBgMsg::HubPassportExchanged { address, result } => match result {
                    Ok((key, token)) => {
                        let ep_base = parse_address(&address).ok().and_then(|p| match p {
                            ParsedAddress::Dmrun(ep) => Some(ep.http_base),
                            _ => None,
                        });
                        let token_trimmed = token.trim().to_string();
                        let key_trimmed = key.trim().to_string();
                        if !token_trimmed.is_empty() {
                            let _ = self.mutate_config_persisted(|cfg| {
                                if let Some(base) = ep_base.as_ref() {
                                    cfg.session_tokens
                                        .insert(base.clone(), token_trimmed.clone());
                                }
                                if !key_trimmed.is_empty()
                                    && (cfg.player_name.trim().is_empty()
                                        || cfg.player_name.trim().eq_ignore_ascii_case("Spaceman"))
                                {
                                    cfg.player_name = key_trimmed.clone();
                                }
                            });
                            self.push_settings_state();
                            self.web_launcher.dirty = true;
                            self.push_launcher_state();
                            let auth_base = ep_base.as_deref().unwrap_or(&address);
                            let effective_player = if !key_trimmed.is_empty() {
                                key_trimmed.clone()
                            } else {
                                self.config.player_name.clone()
                            };
                            let ok_msg = format!(
                                "{} {}",
                                locale.tr("登录成功：", "Signed in as:"),
                                effective_player
                            );
                            self.complete_pending_launch_if_matching(
                                auth_base,
                                &effective_player,
                                &token_trimmed,
                                &ok_msg,
                            );
                        }
                    }
                    Err(err) => {
                        let matches_pending = self.pending_launch.as_ref().is_some_and(|p| {
                            let a = normalize_http_base_key(&address);
                            let b = normalize_http_base_key(&p.http_base);
                            !a.is_empty() && a == b
                        });
                        if matches_pending {
                            let nice = localize_auth_error(locale, &err);
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.send_launcher_auth_feedback(&address, &nice, true, None);
                            }
                        } else {
                            tracing::debug!(
                                "Best-effort Hub Passport exchange for {address} skipped/failed: {err}"
                            );
                        }
                    }
                },
                WebLauncherBgMsg::HubLaunchReady {
                    address,
                    player_name,
                    title,
                    result,
                } => {
                    let parsed_ep = parse_address(address.trim()).ok().and_then(|p| match p {
                        ParsedAddress::Dmrun(ep) => Some(ep),
                        _ => None,
                    });
                    let norm_key = parsed_ep
                        .as_ref()
                        .map(|ep| normalize_http_base_key(&ep.http_base))
                        .unwrap_or_else(|| normalize_http_base_key(&address));
                    if self
                        .passport_exchange_in_flight
                        .as_ref()
                        .is_some_and(|(k, _)| k == &norm_key)
                    {
                        self.passport_exchange_in_flight = None;
                    }
                    match result {
                        Ok((key, token)) => {
                            let token_trimmed = token.trim();
                            let key_trimmed = key.trim();
                            if !token_trimmed.is_empty() {
                                if let Some(ep) = parsed_ep.as_ref() {
                                    let base_key = ep.http_base.clone();
                                    let tok_owned = token_trimmed.to_string();
                                    let key_owned = key_trimmed.to_string();
                                    let _ = self.mutate_config_persisted(|cfg| {
                                        cfg.session_tokens.insert(base_key.clone(), tok_owned);
                                        if !key_owned.is_empty() {
                                            cfg.player_name = key_owned;
                                        }
                                    });
                                    self.web_launcher.dirty = true;
                                }
                            }
                            if self.pending_launch.as_ref().is_some_and(|p| {
                                let a = normalize_http_base_key(&address);
                                let b = normalize_http_base_key(&p.http_base);
                                !a.is_empty() && a == b
                            }) {
                                self.pending_launch = None;
                            }
                            let effective_player = player_name
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("Spaceman"))
                                .or_else(|| (!key_trimmed.is_empty()).then_some(key_trimmed))
                                .or(player_name.as_deref());
                            if self.launch_opts.is_game_window_mode()
                                && self.screen == AppScreen::Launcher
                            {
                                if let Some(ep) = parsed_ep {
                                    self.connect_in_place_from_launcher(
                                        ep,
                                        &address,
                                        effective_player,
                                        (!token_trimmed.is_empty()).then_some(token_trimmed),
                                        title.as_deref(),
                                    );
                                    continue;
                                }
                            }
                            self.spawn_game_window(
                                &address,
                                effective_player,
                                (!token_trimmed.is_empty()).then_some(token_trimmed),
                                title.as_deref(),
                            );
                        }
                        Err(err) => {
                            let nice_err = localize_auth_error(locale, &err);
                            if let Some(ep) = parsed_ep {
                                if self.server_requires_login(&address, &ep.http_base) {
                                    tracing::warn!(
                                        "Auto Hub Passport exchange before launching {address} failed: {err}; opening in-launcher login modal"
                                    );
                                    self.pending_launch = Some(PendingLaunch {
                                        address: address.clone(),
                                        http_base: ep.http_base.clone(),
                                        player_name: player_name.clone(),
                                        title: title.clone(),
                                        in_place: self.launch_opts.is_game_window_mode(),
                                    });
                                    let msg = format!(
                                        "{} ({nice_err})",
                                        locale.tr(
                                            "通行证自动登录失败，请先登录账号后再进入空间站。",
                                            "Automatic passport sign-in failed. Please sign in before entering this station.",
                                        )
                                    );
                                    self.emit_toast(msg.clone(), ToastSeverity::Error, 6.0);
                                    self.prompt_launcher_login(
                                        &ep.http_base,
                                        title.as_deref().unwrap_or(&ep.display_host),
                                        &msg,
                                        true,
                                    );
                                    continue;
                                }
                            }
                            tracing::warn!(
                                "Auto Hub Passport exchange before launching {address} failed: {err}; continuing standard launch"
                            );
                            self.emit_toast(
                                format!(
                                    "{} ({nice_err})",
                                    locale.tr(
                                        "通行证验证超时或失败，正在以标准方式进入空间站…",
                                        "Passport verification timed out or failed; continuing standard launch...",
                                    )
                                ),
                                ToastSeverity::Warning,
                                5.0,
                            );
                            self.spawn_game_window(
                                &address,
                                player_name.as_deref(),
                                None,
                                title.as_deref(),
                            );
                        }
                    }
                }
                WebLauncherBgMsg::WorkspaceAssets(counts) => {
                    self.web_launcher.workspace_assets = counts;
                    self.web_launcher.dirty = true;
                }
                WebLauncherBgMsg::StudioInstances { remote, result } => {
                    self.web_launcher.studio_remote_mode = remote;
                    self.web_launcher.studio_fleet_loading = false;
                    match result {
                        Ok(list) => {
                            self.web_launcher.studio_instances = list;
                            self.web_launcher.studio_fleet_error = None;
                        }
                        Err(err) => {
                            self.web_launcher.studio_fleet_error = Some(err);
                        }
                    }
                    self.web_launcher.dirty = true;
                }
                WebLauncherBgMsg::StudioOpenReady {
                    persona,
                    in_webview,
                    result,
                } => match result {
                    Ok((base_url, token, raw_url, title)) => {
                        let win_id = format!("dmrun_studio_{}", persona.replace('-', "_"));
                        if self.is_automated_run() {
                            if let Some(bridge) = self.ui_bridge.as_ref() {
                                bridge.set_studio_upstream(
                                    Some(base_url.clone()),
                                    Some(token.clone()),
                                );
                            }
                            self.emit_toast(
                                format!("Studio ready ({persona}): {base_url}"),
                                ToastSeverity::Success,
                                4.0,
                            );
                        } else if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.set_studio_upstream(Some(base_url.clone()), Some(token.clone()));
                            let proxy_url = bridge.studio_proxy_url(&persona);
                            bridge.send_studio_embed_open(&proxy_url, &persona, &title, &raw_url);
                        } else {
                            let embed_url = ensure_embed_query_param(&raw_url);
                            if in_webview
                                && self
                                    .webview
                                    .open_studio_url(&win_id, &title, &embed_url, 1380, 880)
                            {
                                self.emit_toast(
                                    format!(
                                        "{} {title}",
                                        locale.tr("已在原生窗口打开", "Opened native window:")
                                    ),
                                    ToastSeverity::Success,
                                    3.5,
                                );
                            } else {
                                self.emit_toast(
                                    format!(
                                        "{} ({embed_url})",
                                        locale.tr(
                                            "无法在应用内打开创作者工坊（内嵌 WebView 不可用）。",
                                            "Unable to open Creator Studio in-app (embedded WebView unavailable).",
                                        )
                                    ),
                                    ToastSeverity::Error,
                                    7.0,
                                );
                            }
                        }
                        self.web_launcher.dirty = true;
                    }
                    Err(err) => {
                        self.emit_toast(
                            format!(
                                "{} {err}",
                                locale
                                    .tr("无法启动 DMRun Studio：", "Failed to start DMRun Studio:")
                            ),
                            ToastSeverity::Error,
                            7.0,
                        );
                        self.web_launcher.dirty = true;
                    }
                },
                WebLauncherBgMsg::UpdaterState {
                    state,
                    candidate,
                    toast_error,
                } => {
                    if let Some(cand) = candidate {
                        self.updater_candidate = Some(cand);
                    }
                    self.updater_state = state;
                    self.push_updater_state();
                    if let Some(err) = toast_error {
                        self.emit_toast(
                            format!(
                                "{} {err}",
                                locale.tr("自动更新失败：", "Auto-update error:")
                            ),
                            ToastSeverity::Error,
                            6.0,
                        );
                    }
                }
                WebLauncherBgMsg::UpdaterInstallLaunched => {
                    self.emit_toast(
                        locale.tr(
                            "正在安装新版本，客户端即将自动重启…",
                            "Installing update — restarting DMRun Client…",
                        ),
                        ToastSeverity::Info,
                        4.0,
                    );
                    // Allow ~300ms for the WebView to render the `installing` state before clean exit.
                    self.updater_quit_at = Some(Instant::now() + Duration::from_millis(300));
                }
            }
        }

        if self.web_launcher.dirty && self.ui_bridge.is_some() {
            self.push_launcher_state();
        }
    }
}
