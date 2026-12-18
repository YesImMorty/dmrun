use super::*;

impl DmrunApp {
    pub(super) fn handle_launcher_auth_action(&mut self, kind: &str, payload: &serde_json::Value) {
        let locale = UiLocale::from_code(&self.config.locale);
        let address = payload
            .get("address")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let tx = self.web_launcher.bg_tx.clone();

        // Global DMRun Hub Passport actions work even when `address` is empty.
        match kind {
            "hub_byond_start" => {
                let mode = payload
                    .get("mode")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        if s.eq_ignore_ascii_case("link") {
                            "link".to_string()
                        } else {
                            "login".to_string()
                        }
                    })
                    .unwrap_or_else(|| "login".to_string());
                let bearer = if mode == "link" {
                    let valid_passport = self
                        .config
                        .hub_passport
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                        .map(str::to_string);
                    if valid_passport.is_none() {
                        let msg = locale
                            .tr(
                                "请先登录 DMRun Hub 账号后再绑定 BYOND。",
                                "Please sign in to your DMRun Hub account before linking BYOND.",
                            )
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                        }
                        self.emit_toast(msg, ToastSeverity::Error, 4.0);
                        return;
                    }
                    valid_passport
                } else {
                    None
                };

                self.web_launcher.cancel_hub_byond_pending();
                let cancel = Arc::new(AtomicBool::new(false));
                self.web_launcher.hub_byond_starting_cancel = Some(Arc::clone(&cancel));
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);

                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let start_res = http.hub_byond_start(&origins, &mode, bearer.as_deref());
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    match start_res {
                        Err(err) => {
                            let _ = tx.send(WebLauncherBgMsg::HubByondStarted {
                                target_address: address,
                                cancel,
                                result: Err(err),
                            });
                        }
                        Ok(started) => {
                            let hub_origin = started.hub_origin.clone();
                            let session_id = started.session_id.clone();
                            let action = if started.mode == "link" {
                                "hub_byond_link".to_string()
                            } else {
                                "hub_byond_login".to_string()
                            };
                            let max_secs = started.expires_in.clamp(30, 300);
                            let _ = tx.send(WebLauncherBgMsg::HubByondStarted {
                                target_address: address.clone(),
                                cancel: Arc::clone(&cancel),
                                result: Ok(started),
                            });

                            let deadline = Instant::now() + Duration::from_secs(max_secs);
                            let mut consecutive_errors = 0u32;
                            while Instant::now() < deadline {
                                for _ in 0..10 {
                                    if cancel.load(Ordering::SeqCst) {
                                        return;
                                    }
                                    std::thread::sleep(Duration::from_millis(150));
                                }
                                if cancel.load(Ordering::SeqCst) {
                                    return;
                                }
                                match http.hub_byond_poll(&hub_origin, &session_id) {
                                    Ok(HubByondPollResult::Pending) => {
                                        consecutive_errors = 0;
                                    }
                                    Ok(HubByondPollResult::Verified(passport_res)) => {
                                        if !cancel.load(Ordering::SeqCst) {
                                            let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                action,
                                                target_address: address,
                                                session_id: Some(session_id),
                                                result: Ok(passport_res),
                                            });
                                        }
                                        return;
                                    }
                                    Ok(HubByondPollResult::Expired) => {
                                        if !cancel.load(Ordering::SeqCst) {
                                            let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                action,
                                                target_address: address,
                                                session_id: Some(session_id),
                                                result: Err("byond_session_expired".to_string()),
                                            });
                                        }
                                        return;
                                    }
                                    Ok(HubByondPollResult::Error(err)) => {
                                        if !cancel.load(Ordering::SeqCst) {
                                            let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                action,
                                                target_address: address,
                                                session_id: Some(session_id),
                                                result: Err(err),
                                            });
                                        }
                                        return;
                                    }
                                    Err(err) => {
                                        consecutive_errors += 1;
                                        if consecutive_errors >= 10 {
                                            if !cancel.load(Ordering::SeqCst) {
                                                let _ =
                                                    tx.send(WebLauncherBgMsg::HubPassportDone {
                                                        action,
                                                        target_address: address,
                                                        session_id: Some(session_id),
                                                        result: Err(err),
                                                    });
                                            }
                                            return;
                                        }
                                    }
                                }
                            }
                            if !cancel.load(Ordering::SeqCst) {
                                let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                    action,
                                    target_address: address,
                                    session_id: Some(session_id),
                                    result: Err("byond_session_expired".to_string()),
                                });
                            }
                        }
                    }
                });
                return;
            }
            "hub_byond_cancel" => {
                let prev = self.web_launcher.cancel_hub_byond_pending();
                let feedback_addr = prev
                    .as_ref()
                    .map(|p| p.target_address.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(address);
                let msg = locale
                    .tr("已取消 BYOND 验证。", "BYOND verification cancelled.")
                    .to_string();
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_launcher_auth_feedback(&feedback_addr, &msg, false, None);
                }
                self.emit_toast(msg, ToastSeverity::Info, 3.0);
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                return;
            }
            "hub_byond_redeem" => {
                let code = payload
                    .get("code")
                    .or_else(|| payload.get("value"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if code.is_empty() {
                    let msg = locale
                        .tr(
                            "请输入 8 位 BYOND 验证码。",
                            "Please enter the 8-character BYOND verification code.",
                        )
                        .to_string();
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                    }
                    return;
                }
                let mode = payload
                    .get("mode")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        if s.eq_ignore_ascii_case("link") {
                            "link".to_string()
                        } else {
                            "login".to_string()
                        }
                    })
                    .unwrap_or_else(|| "login".to_string());
                let bearer = if mode == "link" {
                    let valid_passport = self
                        .config
                        .hub_passport
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                        .map(str::to_string);
                    if valid_passport.is_none() {
                        let msg = locale
                            .tr(
                                "请先登录 DMRun Hub 账号后再绑定 BYOND。",
                                "Please sign in to your DMRun Hub account before linking BYOND.",
                            )
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                        }
                        return;
                    }
                    valid_passport
                } else {
                    None
                };
                let mut origins = derive_hub_api_origins(&self.config.directory_mirrors);
                if let Some(pref) = self
                    .web_launcher
                    .hub_byond_pending
                    .as_ref()
                    .map(|p| p.hub_origin.trim())
                    .filter(|s| !s.is_empty())
                {
                    if let Some(pos) = origins.iter().position(|o| o.eq_ignore_ascii_case(pref)) {
                        origins.remove(pos);
                    }
                    origins.insert(0, pref.to_string());
                }
                let action = if mode == "link" {
                    "hub_byond_link".to_string()
                } else {
                    "hub_byond_redeem".to_string()
                };
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_byond_redeem(&origins, &code, &mode, bearer.as_deref());
                    let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                        action,
                        target_address: address,
                        session_id: None,
                        result: res,
                    });
                });
                return;
            }
            "hub_send_code" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let purpose = payload
                    .get("purpose")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("otp")
                    .to_string();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_send_code(&origins, &email, &purpose);
                    let _ = tx.send(WebLauncherBgMsg::HubCodeSent {
                        target_address: address,
                        result: res,
                    });
                });
                return;
            }
            "hub_email_otp" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_email_otp(&origins, &email, &code);
                    let _ = tx.send(WebLauncherBgMsg::HubEmailOtpDone {
                        target_address: address,
                        result: res,
                    });
                });
                return;
            }
            "hub_complete_profile" => {
                let setup_token = payload
                    .get("setupToken")
                    .or_else(|| payload.get("setup_token"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        self.web_launcher
                            .hub_setup_pending
                            .as_ref()
                            .map(|p| p.setup_token.clone())
                    })
                    .unwrap_or_default();
                let key = payload
                    .get("key")
                    .or_else(|| payload.get("playerName"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let target = if !address.is_empty() {
                    address
                } else {
                    self.web_launcher
                        .hub_setup_pending
                        .as_ref()
                        .map(|p| p.target_address.clone())
                        .unwrap_or_default()
                };
                let mut origins = derive_hub_api_origins(&self.config.directory_mirrors);
                if let Some(pref) = self
                    .web_launcher
                    .hub_setup_pending
                    .as_ref()
                    .map(|p| p.hub_origin.trim())
                    .filter(|s| !s.is_empty())
                {
                    if let Some(pos) = origins.iter().position(|o| o.eq_ignore_ascii_case(pref)) {
                        origins.remove(pos);
                    }
                    origins.insert(0, pref.to_string());
                }
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_complete_profile(
                        &origins,
                        &setup_token,
                        &key,
                        password.as_deref(),
                    );
                    let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                        action: "hub_complete_profile".to_string(),
                        target_address: target,
                        session_id: None,
                        result: res,
                    });
                });
                return;
            }
            "hub_cancel_setup" => {
                self.web_launcher.hub_setup_pending = None;
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                return;
            }
            "hub_set_password" => {
                let Some(bearer) = self
                    .config
                    .hub_passport
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                    .map(str::to_string)
                else {
                    let msg = locale
                        .tr(
                            "请先登录 DMRun 全局账号后再设置密码。",
                            "Please sign in to your DMRun account before setting a password.",
                        )
                        .to_string();
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                    }
                    return;
                };
                let password = payload
                    .get("password")
                    .or_else(|| payload.get("new_password"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_set_password(&origins, &bearer, &password);
                    let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                        action: "hub_set_password".to_string(),
                        target_address: address,
                        session_id: None,
                        result: res,
                    });
                });
                return;
            }
            "hub_bind_dmrun" => {
                let Some(bearer) = self
                    .config
                    .hub_passport
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                    .map(str::to_string)
                else {
                    let msg = locale
                        .tr(
                            "请先登录 BYOND 获取通行证后再绑定 DMRun 账号。",
                            "Please sign in with BYOND first before binding a DMRun account.",
                        )
                        .to_string();
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                    }
                    self.emit_toast(msg, ToastSeverity::Error, 4.0);
                    return;
                };
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let key = payload
                    .get("key")
                    .or_else(|| payload.get("playerName"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_bind_dmrun(
                        &origins,
                        &bearer,
                        &email,
                        &code,
                        &password,
                        key.as_deref(),
                    );
                    let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                        action: "hub_bind_dmrun".to_string(),
                        target_address: address,
                        session_id: None,
                        result: res,
                    });
                });
                return;
            }
            "hub_email_login" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_email_login(&origins, &email, &password);
                    let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                        action: "hub_email_login".to_string(),
                        target_address: address,
                        session_id: None,
                        result: res,
                    });
                });
                return;
            }
            "hub_email_register" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let key = payload
                    .get("key")
                    .or_else(|| payload.get("playerName"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_email_register(&origins, &email, &code, &key, &password);
                    let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                        action: "hub_email_register".to_string(),
                        target_address: address,
                        session_id: None,
                        result: res,
                    });
                });
                return;
            }
            "hub_reset_password" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let password = payload
                    .get("password")
                    .or_else(|| payload.get("new_password"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.hub_reset_password(&origins, &email, &code, &password);
                    let _ = tx.send(WebLauncherBgMsg::PasswordReset {
                        address,
                        result: res,
                    });
                });
                return;
            }
            "hub_external_start" => {
                let provider_id = payload
                    .get("providerId")
                    .or_else(|| payload.get("provider_id"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if provider_id.is_empty() {
                    let msg = locale
                        .tr("未指定社区通行证认证源。", "Missing external SSO provider.")
                        .to_string();
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                    }
                    return;
                }
                let mode = payload
                    .get("mode")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| s.eq_ignore_ascii_case("link"))
                    .map(|_| "link".to_string())
                    .unwrap_or_else(|| "login".to_string());
                let bearer = if mode == "link" {
                    let valid_passport = self
                        .config
                        .hub_passport
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && decode_hub_passport_summary(s).is_some())
                        .map(str::to_string);
                    if valid_passport.is_none() {
                        let msg = locale
                            .tr(
                                "请先登录 DMRun 全局通行证后再绑定社区账号。",
                                "Please sign in to DMRun Passport before linking a community account.",
                            )
                            .to_string();
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                        }
                        self.emit_toast(msg, ToastSeverity::Error, 4.0);
                        return;
                    }
                    valid_passport
                } else {
                    None
                };

                self.web_launcher.cancel_hub_external_pending();
                let origins = derive_hub_api_origins(&self.config.directory_mirrors);
                let mut cb_origins = origins.clone();
                cb_origins.push("http://127.0.0.1".to_string());
                let listener = match DesktopSsoListener::start_with_origins(
                    self.rt.handle(),
                    &address,
                    &cb_origins,
                ) {
                    Ok(l) => l,
                    Err(err) => {
                        let msg = format!(
                            "{} {err}",
                            locale.tr("无法启动本地回调监听：", "Failed to start SSO listener:")
                        );
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                        }
                        self.emit_toast(msg, ToastSeverity::Error, 5.0);
                        return;
                    }
                };
                let desktop_port = listener.port;
                let desktop_state = listener.state.clone();
                if let Some((_, _, mut prev)) = self.web_launcher.sso.take() {
                    prev.cancel();
                }
                self.web_launcher.sso =
                    Some((address.clone(), format!("hub_ext:{provider_id}"), listener));

                let cancel = Arc::new(AtomicBool::new(false));
                self.web_launcher.hub_external_starting_cancel = Some(Arc::clone(&cancel));
                let pid_clone = provider_id.clone();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let start_res = http.hub_external_start(
                        &origins,
                        &pid_clone,
                        &mode,
                        bearer.as_deref(),
                        desktop_port,
                        &desktop_state,
                    );
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    match start_res {
                        Err(err) => {
                            let _ = tx.send(WebLauncherBgMsg::HubExternalStarted {
                                target_address: address,
                                provider_id: pid_clone,
                                cancel,
                                result: Err(err),
                            });
                        }
                        Ok(started) => {
                            let hub_origin = started.hub_origin.clone();
                            let session_id = started.session_id.clone();
                            let action = if started.mode == "link" {
                                "hub_external_link".to_string()
                            } else {
                                "hub_external_login".to_string()
                            };
                            let max_secs = started.expires_in.clamp(30, 600);
                            let _ = tx.send(WebLauncherBgMsg::HubExternalStarted {
                                target_address: address.clone(),
                                provider_id: pid_clone,
                                cancel: Arc::clone(&cancel),
                                result: Ok(started),
                            });

                            // Resilient fallback poll in case the OS browser blocks localhost redirect.
                            let deadline = Instant::now() + Duration::from_secs(max_secs);
                            let mut consecutive_errors = 0u32;
                            while Instant::now() < deadline {
                                for _ in 0..10 {
                                    if cancel.load(Ordering::SeqCst) {
                                        return;
                                    }
                                    std::thread::sleep(Duration::from_millis(200));
                                }
                                if cancel.load(Ordering::SeqCst) {
                                    return;
                                }
                                match http.hub_external_poll(&hub_origin, &session_id) {
                                    Ok(HubExternalPollResult::Pending) => {
                                        consecutive_errors = 0;
                                    }
                                    Ok(HubExternalPollResult::Verified(passport_res)) => {
                                        if !cancel.load(Ordering::SeqCst) {
                                            let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                action,
                                                target_address: address,
                                                session_id: Some(session_id),
                                                result: Ok(passport_res),
                                            });
                                        }
                                        return;
                                    }
                                    Ok(HubExternalPollResult::Expired) => {
                                        return;
                                    }
                                    Ok(HubExternalPollResult::Error(err)) => {
                                        if !cancel.load(Ordering::SeqCst) {
                                            let _ = tx.send(WebLauncherBgMsg::HubPassportDone {
                                                action,
                                                target_address: address,
                                                session_id: Some(session_id),
                                                result: Err(err),
                                            });
                                        }
                                        return;
                                    }
                                    Err(err) => {
                                        consecutive_errors += 1;
                                        if consecutive_errors >= 10 {
                                            if !cancel.load(Ordering::SeqCst) {
                                                let _ =
                                                    tx.send(WebLauncherBgMsg::HubPassportDone {
                                                        action,
                                                        target_address: address,
                                                        session_id: Some(session_id),
                                                        result: Err(err),
                                                    });
                                            }
                                            return;
                                        }
                                    }
                                }
                            }
                        }
                    }
                });
                return;
            }
            "hub_external_cancel" => {
                let prev = self.web_launcher.cancel_hub_external_pending();
                if let Some((addr, pid, mut listener)) = self.web_launcher.sso.take() {
                    if pid.starts_with("hub_ext:") {
                        listener.cancel();
                    } else {
                        self.web_launcher.sso = Some((addr, pid, listener));
                    }
                }
                let feedback_addr = prev
                    .as_ref()
                    .map(|p| p.target_address.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(address);
                let msg = locale
                    .tr("已取消社区通行证登录。", "External SSO sign-in cancelled.")
                    .to_string();
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_launcher_auth_feedback(&feedback_addr, &msg, false, None);
                }
                self.emit_toast(msg, ToastSeverity::Info, 3.0);
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                return;
            }
            "hub_logout" => {
                self.web_launcher.hub_setup_pending = None;
                self.web_launcher.cancel_hub_byond_pending();
                self.web_launcher.cancel_hub_external_pending();
                let _ = self.mutate_config_persisted(|cfg| {
                    cfg.hub_passport = None;
                });
                let msg = locale
                    .tr(
                        "已退出 DMRun Hub 全局账号。",
                        "Signed out of DMRun Hub account.",
                    )
                    .to_string();
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_launcher_auth_feedback(&address, &msg, false, None);
                }
                self.emit_toast(msg, ToastSeverity::Info, 3.0);
                self.push_settings_state();
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                return;
            }
            _ => {}
        }

        let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&address) else {
            let msg = locale
                .tr("服务器地址无效。", "Invalid server address.")
                .to_string();
            if let Some(bridge) = self.ui_bridge.as_ref() {
                bridge.send_launcher_auth_feedback(&address, &msg, true, None);
            }
            return;
        };
        match kind {
            "login" | "email_login" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http
                        .auth_login(&ep, &email, &password)
                        .map(|s| (s.key, s.session_token));
                    let _ = tx.send(WebLauncherBgMsg::AuthDone {
                        address,
                        result: res,
                    });
                });
            }
            "send_code" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let purpose = payload
                    .get("purpose")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("register")
                    .to_string();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.auth_send_code(&ep, &email, &purpose);
                    let _ = tx.send(WebLauncherBgMsg::CodeSent {
                        address,
                        result: res,
                    });
                });
            }
            "register" | "email_register" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let key = payload
                    .get("key")
                    .or_else(|| payload.get("playerName"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http
                        .auth_register(&ep, &email, &password, &key, code.as_deref())
                        .map(|s| (s.key, s.session_token));
                    let _ = tx.send(WebLauncherBgMsg::AuthDone {
                        address,
                        result: res,
                    });
                });
            }
            "reset_password" => {
                let email = payload
                    .get("email")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let code = payload
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let password = payload
                    .get("password")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.auth_reset_password(&ep, &email, &code, &password);
                    let _ = tx.send(WebLauncherBgMsg::PasswordReset {
                        address,
                        result: res,
                    });
                });
            }
            "pubkey" => {
                let cached_auth_cfg = self
                    .lookup_server_probe(&address, &ep.http_base)
                    .and_then(|p| p.auth_config.as_ref());
                if cached_auth_cfg
                    .is_some_and(|cfg| !crate::ui::launcher::auth_config_allows_pubkey(cfg))
                {
                    let msg = crate::ui::launcher::localize_launcher_auth_error(
                        locale,
                        "pubkey_disabled",
                    );
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                    }
                    self.emit_toast(msg, ToastSeverity::Warning, 5.0);
                    return;
                }
                let check_cfg = cached_auth_cfg.is_none();
                let key = payload
                    .get("key")
                    .or_else(|| payload.get("playerName"))
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(self.config.player_name.as_str())
                    .to_string();
                let id = match self
                    .web_launcher
                    .ensure_local_identity(self.is_automated_run())
                {
                    Ok(id) => id,
                    Err(err) => {
                        if let Some(bridge) = self.ui_bridge.as_ref() {
                            bridge.send_launcher_auth_feedback(&address, &err, true, None);
                        }
                        return;
                    }
                };
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = if check_cfg
                        && http.fetch_auth_config(&ep).ok().is_some_and(|cfg| {
                            !crate::ui::launcher::auth_config_allows_pubkey(&cfg)
                        }) {
                        Err("pubkey_disabled".to_string())
                    } else {
                        http.auth_pubkey_tofu_login(&ep, &key, &id)
                            .map(|s| (s.key, s.session_token))
                            .map_err(crate::ui::launcher::map_pubkey_auth_error)
                    };
                    let _ = tx.send(WebLauncherBgMsg::AuthDone {
                        address,
                        result: res,
                    });
                });
            }
            "token" | "paste_token" => {
                let token = payload
                    .get("token")
                    .or_else(|| payload.get("value"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http.auth_me(&ep, &token).map(|s| (s.key, s.session_token));
                    let _ = tx.send(WebLauncherBgMsg::AuthDone {
                        address,
                        result: res,
                    });
                });
            }
            "passport" | "paste_passport" => {
                let mut passport = payload
                    .get("passport")
                    .or_else(|| payload.get("value"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if passport.is_empty()
                    && payload
                        .get("useHubPassport")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false)
                {
                    if let Some(saved) = self.config.hub_passport.as_deref() {
                        passport = saved.trim().to_string();
                    }
                }
                self.rt.spawn_blocking(move || {
                    let http = HttpClient::new();
                    let res = http
                        .auth_passport_exchange(&ep, &passport)
                        .map(|s| (s.key, s.session_token));
                    let _ = tx.send(WebLauncherBgMsg::AuthDone {
                        address,
                        result: res,
                    });
                });
            }
            other => {
                let msg = format!(
                    "{} ({other})",
                    locale.tr(
                        "不支持的认证操作类型。",
                        "Unsupported authentication action."
                    )
                );
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_launcher_auth_feedback(&address, &msg, true, None);
                }
            }
        }
    }

    pub(super) fn start_local_dme(
        &mut self,
        dme_path: &str,
        port_override: Option<u16>,
        lenient: bool,
        defines: &[String],
    ) {
        let locale = UiLocale::from_code(&self.config.locale);
        let trimmed = dme_path.trim();
        if trimmed.is_empty() {
            self.emit_toast(
                locale.tr(
                    "请先选择 .dme 工程文件。",
                    "Select a .dme project file first.",
                ),
                ToastSeverity::Warning,
                4.0,
            );
            return;
        }
        let Some(dmrun_bin) = discover_dmrun_binary() else {
            let avail = probe_studio_availability();
            let is_zh = locale.is_zh();
            self.emit_toast(avail.friendly_error(is_zh), ToastSeverity::Error, 6.0);
            return;
        };
        let port = port_override.filter(|&p| p > 0).unwrap_or_else(|| {
            std::net::TcpListener::bind(("127.0.0.1", 0))
                .and_then(|l| l.local_addr())
                .map(|a| a.port())
                .unwrap_or(8380)
        });
        self.web_launcher.running_dme = None;
        let mut cmd = std::process::Command::new(&dmrun_bin);
        cmd.arg("run")
            .arg(trimmed)
            .arg("--http")
            .arg(port.to_string());
        if lenient {
            cmd.arg("--lenient");
        }
        for d in defines {
            let s = d.trim();
            if !s.is_empty() {
                cmd.arg("-D").arg(s);
            }
        }
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        match cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                let http_url = format!("http://127.0.0.1:{port}");
                self.web_launcher.running_dme = Some(RunningLocalDme {
                    path: trimmed.to_string(),
                    http_url: http_url.clone(),
                    pid,
                    child,
                });
                self.emit_toast(
                    format!(
                        "{} {http_url}",
                        locale.tr("本地世界已启动：", "Local world started at:")
                    ),
                    ToastSeverity::Success,
                    4.0,
                );
                self.web_launcher.dirty = true;
            }
            Err(err) => {
                self.emit_toast(
                    format!(
                        "{} {err}",
                        locale.tr("无法启动本地世界：", "Failed to start local world:")
                    ),
                    ToastSeverity::Error,
                    5.0,
                );
            }
        }
    }

    pub(super) fn handle_launcher_native_action(
        &mut self,
        action: &str,
        payload: &serde_json::Value,
    ) -> bool {
        let locale = UiLocale::from_code(&self.config.locale);
        match action {
            "launcher_refresh_directory" => {
                self.refresh_directory_async(payload.get("mirror").and_then(|m| m.as_str()));
                true
            }
            "launcher_probe_server" => {
                if let Some(addr) = payload.get("address").and_then(serde_json::Value::as_str) {
                    self.probe_server_async(addr.to_string());
                }
                true
            }
            "launcher_launch_game" => {
                let addr = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let player = payload
                    .get("playerName")
                    .or_else(|| payload.get("player_name"))
                    .and_then(serde_json::Value::as_str);
                let token = payload
                    .get("sessionToken")
                    .or_else(|| payload.get("session_token"))
                    .and_then(serde_json::Value::as_str);
                let title = payload.get("title").and_then(serde_json::Value::as_str);
                self.launch_game_with_hub_passport(addr, player, token, title);
                true
            }
            "launcher_save_favorite" => {
                let addr = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if !addr.is_empty() {
                    let name = payload
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(addr);
                    let desc = payload
                        .get("description")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .trim();
                    let featured = payload
                        .get("featured")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    let addr_s = addr.to_string();
                    let name_s = name.to_string();
                    let desc_s = desc.to_string();
                    let _ = self.mutate_config_persisted(|cfg| {
                        if let Some(existing) = cfg
                            .favorites
                            .iter_mut()
                            .find(|f| f.address.eq_ignore_ascii_case(&addr_s))
                        {
                            existing.name = name_s;
                            existing.description = desc_s;
                            existing.featured = featured;
                        } else {
                            cfg.favorites.push(FavoriteServer {
                                name: name_s,
                                address: addr_s,
                                description: desc_s,
                                featured,
                            });
                        }
                    });
                    self.emit_toast(
                        locale.tr("已保存至收藏站点。", "Saved to favorites."),
                        ToastSeverity::Success,
                        3.0,
                    );
                    self.web_launcher.dirty = true;
                }
                true
            }
            "launcher_remove_favorite" => {
                if let Some(addr) = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                {
                    let addr_s = addr.to_string();
                    let mut removed = false;
                    let _ = self.mutate_config_persisted(|cfg| {
                        let before = cfg.favorites.len();
                        cfg.favorites
                            .retain(|f| !f.address.eq_ignore_ascii_case(&addr_s));
                        removed = cfg.favorites.len() != before;
                    });
                    if removed {
                        self.emit_toast(
                            locale.tr("已移除收藏站点。", "Removed favorite server."),
                            ToastSeverity::Info,
                            3.0,
                        );
                        self.web_launcher.dirty = true;
                    }
                }
                true
            }
            "launcher_start_sso" => {
                let addr = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let provider_id = payload
                    .get("providerId")
                    .or_else(|| payload.get("provider_id"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let sso_action = payload
                    .get("action")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("login");
                let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&addr) else {
                    self.emit_toast(
                        locale.tr("服务器地址无效。", "Invalid server address."),
                        ToastSeverity::Error,
                        4.0,
                    );
                    return true;
                };
                let _ = self.start_desktop_sso_handoff(&ep, &addr, &provider_id, sso_action, None);
                true
            }
            "launcher_cancel_sso" => {
                self.pending_launch = None;
                let payload_addr = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let cancelled_addr =
                    if let Some((addr, _, mut listener)) = self.web_launcher.sso.take() {
                        listener.cancel();
                        addr
                    } else {
                        payload_addr
                    };
                let msg = locale
                    .tr("已取消浏览器登录。", "Browser sign-in cancelled.")
                    .to_string();
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_launcher_auth_feedback(&cancelled_addr, &msg, false, None);
                }
                self.emit_toast(msg, ToastSeverity::Info, 3.0);
                self.web_launcher.dirty = true;
                self.push_launcher_state();
                true
            }
            "launcher_close_auth_modal" => {
                self.pending_launch = None;
                true
            }
            "launcher_pick_path" => {
                if self.is_automated_run() {
                    return true;
                }
                let target = payload
                    .get("target")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("studio_workspace")
                    .to_string();
                let kind = payload
                    .get("kind")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(if target == "local_dme" {
                        "dme"
                    } else {
                        "folder"
                    })
                    .to_string();
                let initial_dir = payload
                    .get("initialDir")
                    .or_else(|| payload.get("initial_dir"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .or_else(|| match target.as_str() {
                        "studio_workspace" => {
                            let ws = self.config.studio_workspace.trim();
                            (!ws.is_empty()).then(|| PathBuf::from(ws))
                        }
                        "local_dir" | "local_dme" => Some(self.web_launcher.local_dir.clone()),
                        _ => None,
                    });
                let port = payload
                    .get("port")
                    .and_then(serde_json::Value::as_u64)
                    .map(|p| p as u16)
                    .filter(|&p| p > 0);
                let lenient = payload
                    .get("lenient")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true);
                let title = match target.as_str() {
                    "studio_workspace" => locale
                        .tr("选择工坊工作区文件夹", "Select Studio Workspace Folder")
                        .to_string(),
                    "local_dir" => locale
                        .tr("选择本地世界文件夹", "Select Local Worlds Folder")
                        .to_string(),
                    "local_dme" => locale
                        .tr("选择 .dme 项目文件", "Select .dme Project File")
                        .to_string(),
                    _ => locale.tr("选择路径", "Select Path").to_string(),
                };
                let tx = self.web_launcher.bg_tx.clone();
                self.rt.spawn_blocking(move || {
                    let result = pick_native_path(&kind, initial_dir.as_deref(), Some(&title));
                    let _ = tx.send(WebLauncherBgMsg::PathPicked {
                        target,
                        port,
                        lenient,
                        result,
                    });
                });
                true
            }
            "launcher_logout_sso" => {
                let raw_addr = payload
                    .get("address")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let domain_key = payload
                    .get("domainKey")
                    .or_else(|| payload.get("domain_key"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let logout_all = payload
                    .get("all")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false)
                    || (domain_key.is_empty()
                        && (raw_addr.is_empty()
                            || raw_addr.eq_ignore_ascii_case("all")
                            || raw_addr == "*"));
                if !domain_key.is_empty() {
                    let mut revoked_tokens: Vec<(String, String)> = Vec::new();
                    let _ = self.mutate_config_persisted(|cfg| {
                        if let Some(removed) = cfg.sso_domain_sessions.remove(domain_key) {
                            for st in &removed.stations {
                                let norm = normalize_http_base_key(st);
                                let keys_to_drop: Vec<String> = cfg
                                    .session_tokens
                                    .keys()
                                    .filter(|k| normalize_http_base_key(k) == norm)
                                    .cloned()
                                    .collect();
                                for k in keys_to_drop {
                                    if let Some(tok) = cfg.session_tokens.remove(&k) {
                                        if !tok.trim().is_empty() {
                                            revoked_tokens.push((k, tok));
                                        }
                                    }
                                }
                            }
                        }
                    });
                    for (addr_key, token) in revoked_tokens {
                        if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&addr_key) {
                            self.rt.spawn_blocking(move || {
                                let _ = HttpClient::new().auth_logout(&ep, &token);
                            });
                        }
                    }
                    let msg = locale.tr(
                        "已退出该社区 SSO 登录态。",
                        "Signed out of community SSO domain.",
                    );
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(raw_addr, msg, false, None);
                    }
                    self.emit_toast(msg, ToastSeverity::Info, 3.0);
                    self.web_launcher.dirty = true;
                    self.push_launcher_state();
                } else if logout_all {
                    let mut drained = std::collections::HashMap::new();
                    let _ = self.mutate_config_persisted(|cfg| {
                        drained = std::mem::take(&mut cfg.session_tokens);
                        cfg.sso_domain_sessions.clear();
                    });
                    let mut revoked_any = false;
                    for (addr_key, token) in drained {
                        if token.trim().is_empty() {
                            continue;
                        }
                        revoked_any = true;
                        if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&addr_key) {
                            self.rt.spawn_blocking(move || {
                                let _ = HttpClient::new().auth_logout(&ep, &token);
                            });
                        }
                    }
                    let msg = if revoked_any {
                        locale.tr("已退出全部站点登录。", "Signed out of all stations.")
                    } else {
                        locale.tr(
                            "当前没有已保存的登录会话。",
                            "No saved sessions to sign out.",
                        )
                    };
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback("", msg, false, None);
                    }
                    self.emit_toast(msg, ToastSeverity::Info, 3.0);
                    self.web_launcher.dirty = true;
                    self.push_launcher_state();
                } else {
                    let (base, ep_opt) = match parse_address(raw_addr) {
                        Ok(ParsedAddress::Dmrun(ep)) => (ep.http_base.clone(), Some(ep)),
                        _ => (raw_addr.to_string(), None),
                    };
                    let stripped = base.trim_end_matches('/').to_string();
                    let with_slash = if stripped.is_empty() {
                        base.clone()
                    } else {
                        format!("{stripped}/")
                    };
                    let norm_station = normalize_http_base_key(&base);
                    let keys = [raw_addr.to_string(), base, stripped, with_slash];
                    let mut tokens_to_revoke: Vec<String> = Vec::new();
                    let _ = self.mutate_config_persisted(|cfg| {
                        for key in &keys {
                            if let Some(tok) = cfg.session_tokens.remove(key) {
                                if !tok.trim().is_empty() && !tokens_to_revoke.contains(&tok) {
                                    tokens_to_revoke.push(tok);
                                }
                            }
                        }
                        cfg.sso_domain_sessions.retain(|_, dom| {
                            dom.stations
                                .retain(|s| !s.eq_ignore_ascii_case(&norm_station));
                            !dom.stations.is_empty()
                        });
                    });
                    if let Some(ep) = ep_opt {
                        for token in tokens_to_revoke {
                            let ep_clone = ep.clone();
                            self.rt.spawn_blocking(move || {
                                let _ = HttpClient::new().auth_logout(&ep_clone, &token);
                            });
                        }
                    }
                    let msg = locale.tr("已退出当前站点登录。", "Signed out of station.");
                    if let Some(bridge) = self.ui_bridge.as_ref() {
                        bridge.send_launcher_auth_feedback(raw_addr, msg, false, None);
                    }
                    self.emit_toast(msg, ToastSeverity::Info, 3.0);
                    self.web_launcher.dirty = true;
                    self.push_launcher_state();
                }
                true
            }
            "launcher_auth_submit" => {
                if let Some(kind) = payload.get("kind").and_then(serde_json::Value::as_str) {
                    self.handle_launcher_auth_action(kind, payload);
                }
                true
            }
            "launcher_auth_login" => {
                self.handle_launcher_auth_action("login", payload);
                true
            }
            "launcher_auth_send_code" => {
                self.handle_launcher_auth_action("send_code", payload);
                true
            }
            "launcher_auth_register" => {
                self.handle_launcher_auth_action("register", payload);
                true
            }
            "launcher_auth_reset_password" => {
                self.handle_launcher_auth_action("reset_password", payload);
                true
            }
            "launcher_auth_pubkey" => {
                self.handle_launcher_auth_action("pubkey", payload);
                true
            }
            "launcher_auth_token" => {
                self.handle_launcher_auth_action("token", payload);
                true
            }
            "launcher_auth_passport" => {
                self.handle_launcher_auth_action("passport", payload);
                true
            }
            "launcher_scan_local" => {
                let req = payload
                    .get("dir")
                    .or_else(|| payload.get("path"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let go_parent = payload
                    .get("parent")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                let base_dir = if req.is_empty() {
                    self.web_launcher.local_dir.clone()
                } else {
                    PathBuf::from(req)
                };
                let target = if go_parent || req == ".." {
                    base_dir.parent().map(PathBuf::from).unwrap_or(base_dir)
                } else {
                    base_dir
                };
                self.web_launcher.scan_dir(target);
                true
            }
            "launcher_run_local_dme" => {
                let dme_path = payload
                    .get("dmePath")
                    .or_else(|| payload.get("path"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let port = payload
                    .get("port")
                    .and_then(serde_json::Value::as_u64)
                    .map(|p| p as u16)
                    .filter(|&p| p > 0);
                let lenient = payload
                    .get("lenient")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true);
                let defines: Vec<String> = payload
                    .get("defines")
                    .and_then(serde_json::Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|d| d.as_str().map(str::trim))
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                self.start_local_dme(dme_path, port, lenient, &defines);
                true
            }
            "launcher_stop_local_dme" => {
                if self.web_launcher.running_dme.take().is_some() {
                    self.emit_toast(
                        locale.tr("已停止本地世界进程。", "Stopped local world server."),
                        ToastSeverity::Info,
                        3.0,
                    );
                    self.web_launcher.dirty = true;
                }
                true
            }
            "launcher_open_studio" => {
                let persona = payload
                    .get("persona")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("atelier")
                    .to_string();
                let workspace = payload
                    .get("workspace")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| self.config.studio_workspace.clone());
                let force_local =
                    payload.get("remote").and_then(serde_json::Value::as_bool) == Some(false);
                let remote_url = if force_local {
                    String::new()
                } else {
                    payload
                        .get("remoteUrl")
                        .or_else(|| payload.get("remote_url"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .map(str::to_string)
                        .unwrap_or_else(|| self.config.studio_remote_url.clone())
                };
                let remote_token = if force_local {
                    String::new()
                } else {
                    payload
                        .get("remoteToken")
                        .or_else(|| payload.get("remote_token"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .map(str::to_string)
                        .unwrap_or_else(|| self.config.studio_remote_token.clone())
                };
                let in_webview = payload
                    .get("inWebview")
                    .or_else(|| payload.get("in_webview"))
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true);
                let save_ws = !workspace.trim().is_empty();
                let save_remote_url = !force_local
                    && (payload.get("remoteUrl").is_some() || payload.get("remote_url").is_some());
                let save_remote_token = !force_local
                    && (payload.get("remoteToken").is_some()
                        || payload.get("remote_token").is_some());
                if save_ws || save_remote_url || save_remote_token {
                    let ws_clone = workspace.clone();
                    let url_clone = remote_url.clone();
                    let tok_clone = remote_token.clone();
                    let _ = self.mutate_config_persisted(|cfg| {
                        if save_ws {
                            cfg.studio_workspace = ws_clone;
                        }
                        if save_remote_url {
                            cfg.studio_remote_url = url_clone;
                        }
                        if save_remote_token {
                            cfg.studio_remote_token = tok_clone;
                        }
                    });
                }
                self.handle_open_studio(persona, workspace, remote_url, remote_token, in_webview);
                self.web_launcher.dirty = true;
                true
            }
            "launcher_close_studio" => {
                if let Some(bridge) = self.ui_bridge.as_ref() {
                    bridge.send_studio_embed_close();
                }
                true
            }
            "launcher_refresh_studio" => {
                if let Some(ws) = payload
                    .get("workspace")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    self.config.studio_workspace = ws.to_string();
                }
                let mut dirty_remote = false;
                if let Some(url) = payload
                    .get("remoteUrl")
                    .or_else(|| payload.get("remote_url"))
                    .and_then(serde_json::Value::as_str)
                {
                    let trimmed_url = url.trim();
                    let raw_tok = payload
                        .get("remoteToken")
                        .or_else(|| payload.get("remote_token"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or(self.config.studio_remote_token.as_str());
                    if trimmed_url.is_empty() {
                        self.config.studio_remote_url.clear();
                    } else if let Ok((norm_url, norm_tok)) =
                        normalize_studio_url_and_token(trimmed_url, raw_tok)
                    {
                        self.config.studio_remote_url = norm_url;
                        if !norm_tok.is_empty() {
                            self.config.studio_remote_token = norm_tok;
                        }
                    } else {
                        self.config.studio_remote_url = trimmed_url.to_string();
                    }
                    dirty_remote = true;
                }
                if let Some(tok) = payload
                    .get("remoteToken")
                    .or_else(|| payload.get("remote_token"))
                    .and_then(serde_json::Value::as_str)
                {
                    self.config.studio_remote_token = tok.trim().to_string();
                    dirty_remote = true;
                }
                if dirty_remote {
                    let url_clone = self.config.studio_remote_url.clone();
                    let tok_clone = self.config.studio_remote_token.clone();
                    let _ = self.mutate_config_persisted(|cfg| {
                        cfg.studio_remote_url = url_clone;
                        cfg.studio_remote_token = tok_clone;
                    });
                }
                let remote = payload
                    .get("remote")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(!self.config.studio_remote_url.trim().is_empty());
                self.refresh_studio_async(remote);
                true
            }
            "save_sso_providers" => {
                if let Some(val) = payload
                    .get("providers")
                    .or_else(|| payload.get("ssoProviders"))
                {
                    match serde_json::from_value::<Vec<SsoProviderConfig>>(val.clone()) {
                        Ok(list) => {
                            let _ = self.mutate_config_persisted(|cfg| {
                                cfg.sso_providers = list;
                            });
                            self.push_settings_state();
                            self.web_launcher.dirty = true;
                            self.emit_toast(
                                locale.tr("已更新 SSO 登录配置。", "Saved SSO providers."),
                                ToastSeverity::Success,
                                4.0,
                            );
                        }
                        Err(err) => {
                            self.emit_toast(
                                format!("Invalid SSO providers payload: {err}"),
                                ToastSeverity::Error,
                                5.0,
                            );
                        }
                    }
                }
                true
            }
            "save_directory_mirrors" => {
                if let Some(arr) = payload
                    .get("mirrors")
                    .or_else(|| payload.get("directoryMirrors"))
                    .and_then(serde_json::Value::as_array)
                {
                    let mut out = Vec::new();
                    for item in arr {
                        if let Some(raw) = item.as_str() {
                            if let Ok(u) = normalize_directory_mirror_url(raw) {
                                if !out.contains(&u) {
                                    out.push(u);
                                }
                            }
                        }
                    }
                    let next_mirrors = if out.is_empty() {
                        default_directory_mirrors()
                    } else {
                        out
                    };
                    let _ = self.mutate_config_persisted(|cfg| {
                        cfg.directory_mirrors = next_mirrors;
                    });
                    self.push_settings_state();
                    self.refresh_directory_async(None);
                    self.emit_toast(
                        locale.tr("已更新站点目录镜像源。", "Updated directory mirrors."),
                        ToastSeverity::Success,
                        4.0,
                    );
                }
                true
            }
            "register_protocol" => {
                if !self.is_automated_run() {
                    match std::env::current_exe()
                        .map_err(|e| format!("Failed to locate executable: {e}"))
                        .and_then(|exe| crate::protocol::register_os_protocol_handler(&exe))
                    {
                        Ok(detail) => {
                            self.emit_toast(
                                format!(
                                    "{} {detail}",
                                    locale.tr(
                                        "已注册 dmrun:// 与 dmruns:// 协议：",
                                        "Registered dmrun:// & dmruns:// handlers:",
                                    )
                                ),
                                ToastSeverity::Success,
                                5.0,
                            );
                        }
                        Err(err) => {
                            self.emit_toast(
                                format!(
                                    "{} {err}",
                                    locale.tr("协议注册失败：", "Protocol registration failed:")
                                ),
                                ToastSeverity::Error,
                                6.0,
                            );
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }
}
