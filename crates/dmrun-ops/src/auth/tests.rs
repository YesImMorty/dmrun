use super::*;

fn fixture(verify: bool) -> (tempfile::TempDir, Auth) {
    let dir = tempfile::tempdir().unwrap();
    let mut auth = Auth::open(dir.path(), false, Some(8382)).unwrap();
    auth.verify_email = verify;
    auth.mail = Mailer::Dev;
    auth.offline_link = false;
    (dir, auth)
}
fn post(auth: &Auth, path: &str, body: Value) -> Result<Value> {
    auth.request(path, "", &body, "test")
}
fn account(email: &str, key: &str) -> Value {
    json!({"email":email,"key":key,"password":"secret phrase"})
}
fn set_code(auth: &Auth, email: &str, purpose: &str, code: &str, ttl: i64) {
    auth.connect()
        .unwrap()
        .execute(
            "INSERT OR REPLACE INTO email_codes VALUES (?,?,?,?,0,0)",
            params![email, purpose, password_hash(code), now() + ttl],
        )
        .unwrap();
}

#[test]
fn reopening_the_auth_database_keeps_sessions() {
    let (dir, auth) = fixture(false);
    let response = post(&auth, "register", account("owner@example.com", "Owner")).unwrap();
    let token = response["session_token"].as_str().unwrap();
    drop(auth);
    let reopened = Auth::open(dir.path(), false, None).unwrap();
    assert_eq!(reopened.game_key(token).unwrap(), "Owner");
    assert_eq!(reopened.db, dir.path().join("dmrun-auth.sqlite"));
}

#[test]
fn password_derivation_and_login_limits() {
    let (_dir, auth) = fixture(false);
    let hash = password_hash("secret phrase");
    assert_ne!(hash, password_hash("secret phrase"));
    assert!(verifies("secret phrase", &hash));
    assert!(!verifies("wrong", &hash));
    assert_eq!(DUMMY_HASH.split('$').next_back().unwrap().len(), 64);
    let user = account(" Test@Example.COM ", "Example Key");
    let res = post(&auth, "register", user.clone()).unwrap();
    assert_eq!(res["ckey"], "examplekey");
    assert_eq!(res["email"], "test@example.com");
    assert_eq!(res["session_token"].as_str().unwrap().len(), 64);
    assert_eq!(
        post(&auth, "register", account("test@example.com", "Else")),
        Err(TAKEN)
    );
    assert_eq!(
        post(
            &auth,
            "register",
            account("else@example.com", "Example-Key")
        ),
        Err(TAKEN)
    );
    assert_eq!(
        post(&auth, "login", user.clone()).unwrap()["key"],
        "Example Key"
    );
    for _ in 0..5 {
        assert_eq!(
            post(
                &auth,
                "login",
                json!({"email":"test@example.com","password":"wrong"})
            ),
            Err(DENIED)
        );
    }
    assert_eq!(post(&auth, "login", user), Err(LIMITED));
}
#[test]
fn verification_expiry_attempts_and_reset_revoke_credentials() {
    let (_dir, auth) = fixture(true);
    let email = "owner@example.com";
    let mut user = account(email, "Owner");
    user["code"] = json!("010203");
    let request = json!({"email":email,"purpose":"register"});
    assert!(post(&auth, "send-code", request.clone()).is_ok());
    assert_eq!(post(&auth, "send-code", request), Err(LIMITED));
    set_code(&auth, email, "register", "010203", -1);
    assert_eq!(post(&auth, "register", user.clone()), Err(CODE));
    set_code(&auth, email, "register", "010203", 100);
    for _ in 0..5 {
        assert_eq!(
            post(
                &auth,
                "register",
                json!({"code":"111111","key":"Owner","email":email,"password":"secret phrase"})
            ),
            Err(CODE)
        );
    }
    assert_eq!(post(&auth, "register", user.clone()), Err(CODE));
    set_code(&auth, email, "register", "010203", 100);
    let session = post(&auth, "register", user.clone()).unwrap();
    let token = session["session_token"].as_str().unwrap();
    assert_eq!(post(&auth, "register", user), Err(CODE));
    let second = post(&auth, "login", account(email, "")).unwrap();
    let link = auth
        .request("byond/link-start", token, &json!({}), "test")
        .unwrap();
    set_code(&auth, email, "reset", "980132", 100);
    let reset = json!({"email":email,"new_password":"another phrase","code":"980132"});
    post(&auth, "reset-password", reset.clone()).unwrap();
    assert_eq!(post(&auth, "reset-password", reset), Err(CODE));
    assert_eq!(auth.game_key(token), Err(DENIED));
    assert_eq!(
        auth.game_key(second["session_token"].as_str().unwrap()),
        Err(DENIED)
    );
    assert_eq!(
        auth.connect()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM byond_link_codes WHERE code_hash=?",
                [byond::ticket_hash(link["code"].as_str().unwrap()).unwrap()],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    assert_eq!(post(&auth, "login", account(email, "")), Err(DENIED));
    let session = post(
        &auth,
        "login",
        json!({"email":email,"password":"another phrase"}),
    )
    .unwrap();
    let fresh = session["session_token"].as_str().unwrap();
    auth.request("logout", fresh, &Value::Null, "test").unwrap();
    assert_eq!(auth.game_key(fresh), Err(DENIED));
}
#[test]
fn native_commands_require_a_verified_socket_and_tickets_are_single_use() {
    let (_dir, auth) = fixture(false);
    let peer = "127.0.0.1".parse().unwrap();
    let mut native = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
    native.key = "Returning-Key".into();
    native.ckey = "returningkey".into();
    native.is_guest = false;
    let session = post(&auth, "register", account("alice@example.com", "NewPlayer")).unwrap();
    let token = session["session_token"].as_str().unwrap();
    let link = auth
        .request("byond/link-start", token, &Value::Null, "test")
        .unwrap();
    let command = format!(".byondlink {}", link["code"].as_str().unwrap());
    assert!(auth
        .native_command(&command, &native, false, peer)
        .unwrap()
        .contains("required"));
    assert!(auth
        .native_command(".weblogin", &native, false, peer)
        .unwrap()
        .contains("required"));
    assert_eq!(auth.game_key(token).unwrap(), "NewPlayer");
    assert!(auth
        .native_command(&command, &native, true, peer)
        .unwrap()
        .starts_with("Linked."));
    assert!(auth
        .native_command(&command, &native, true, peer)
        .unwrap()
        .contains("expired"));
    assert_eq!(auth.game_key(token).unwrap(), "Returning-Key");
    assert_eq!(
        post(&auth, "register", account("x@example.com", "NewPlayer")),
        Err(TAKEN)
    );
    assert!(!auth.native_world_access("newplayer").unwrap());
    assert!(auth.native_world_access("returningkey").unwrap());
    assert!(auth.native_world_access("firstseeker").unwrap());
    assert_eq!(
        post(&auth, "register", account("x@example.com", "FirstSeeker")),
        Err(TAKEN)
    );
    let msg = auth
        .native_command(".weblogin", &native, true, peer)
        .unwrap();
    let code = msg.split_whitespace().nth(3).unwrap();
    let body = json!({"code":code});
    assert_eq!(
        post(&auth, "byond/redeem", body.clone()).unwrap()["email"],
        "alice@example.com"
    );
    assert_eq!(post(&auth, "byond/redeem", body), Err(CODE));
    native.is_guest = true;
    assert!(auth
        .native_command(".weblogin", &native, true, peer)
        .unwrap()
        .contains("required"));
}
#[test]
fn unverified_recovery_address_cannot_take_over_a_linked_identity() {
    let (_dir, mut auth) = fixture(false);
    let email = "unconfirmed@example.com";
    let session = post(&auth, "register", account(email, "Alias")).unwrap();
    let token = session["session_token"].as_str().unwrap();
    let link = auth
        .request("byond/link-start", token, &Value::Null, "test")
        .unwrap();
    let mut native = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
    native.key = "Veteran".into();
    native.ckey = "veteran".into();
    native.is_guest = false;
    let peer = "127.0.0.1".parse().unwrap();
    // Include a recovery code that predates the binding.
    set_code(&auth, email, "reset", "123456", 60);
    let command = format!(".byondlink {}", link["code"].as_str().unwrap());
    assert!(auth
        .native_command(&command, &native, true, peer)
        .unwrap()
        .starts_with("Linked."));
    let reset = json!({"email":email,"new_password":"new password","code":"123456"});
    assert_eq!(post(&auth, "reset-password", reset), Err(CODE));

    let second = post(&auth, "register", account("other@example.com", "Other")).unwrap();
    let link = auth
        .request(
            "byond/link-start",
            second["session_token"].as_str().unwrap(),
            &Value::Null,
            "test",
        )
        .unwrap();
    let conflict = format!(".byondlink {}", link["code"].as_str().unwrap());
    assert!(auth
        .native_command(&conflict, &native, true, peer)
        .unwrap()
        .contains("already claimed"));

    auth.verify_email = true;
    assert_eq!(auth.game_key(token), Err(DENIED));
    let login = auth
        .native_command(".weblogin", &native, true, peer)
        .unwrap();
    let code = login.split_whitespace().nth(3).unwrap();
    let hub = post(&auth, "byond/redeem", json!({"code":code})).unwrap();
    let token = hub["session_token"].as_str().unwrap();
    let rotated = auth
        .request(
            "change-password",
            token,
            &json!({"password":"secret phrase","new_password":"second password"}),
            "test",
        )
        .unwrap();
    assert_eq!(auth.game_key(token), Err(DENIED));
    let token = rotated["session_token"].as_str().unwrap();
    assert_eq!(auth.game_key(token).unwrap(), "Veteran");
    auth.request(
        "send-code",
        token,
        &json!({"email":email,"purpose":"register"}),
        "test",
    )
    .unwrap();
    assert_eq!(
        auth.connect()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM email_codes WHERE purpose='register'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
    set_code(&auth, email, "register", "012345", 60);
    let verified = auth
        .request(
            "attach-email",
            token,
            &json!({"email":email,"new_password":"confirmed password","code":"012345"}),
            "test",
        )
        .unwrap();
    assert_eq!(verified["email_verified"], true);
    assert_eq!(verified["byond_ckey"], "veteran");
}

#[test]
fn byond_only_session_can_attach_a_verified_email() {
    let (_dir, auth) = fixture(true);
    let code = byond::ticket();
    auth.connect()
        .unwrap()
        .execute(
            "INSERT INTO byond_link_codes (code_hash,byond_ckey,display_key,direction,expires_at)
        VALUES (?,'byondname','ByondName','login',?)",
            params![byond::ticket_hash(&code).unwrap(), now() + 60],
        )
        .unwrap();
    let session = post(&auth, "byond/redeem", json!({"code":code})).unwrap();
    assert!(session["email"].is_null());
    let token = session["session_token"].as_str().unwrap();
    let body =
        json!({"email":"new@example.com","new_password":"attached password","code":"123456"});
    assert_eq!(
        auth.request("attach-email", token, &body, "test"),
        Err(CODE)
    );
    set_code(&auth, "new@example.com", "register", "123456", 60);
    assert_eq!(
        auth.request("attach-email", token, &body, "test").unwrap()["byond_ckey"],
        "byondname"
    );
    assert_eq!(auth.game_key(token), Err(DENIED));
    let session = post(
        &auth,
        "login",
        json!({"email":"NEW@example.com","password":"attached password"}),
    )
    .unwrap();
    assert_eq!(session["key"], "ByondName");
}

fn mock_http(
    status: u16,
    response: Value,
    check: impl FnOnce(&mut tiny_http::Request) + Send + 'static,
) -> (String, std::thread::JoinHandle<()>) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.server_addr());
    let worker = std::thread::spawn(move || {
        let mut req = server
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .expect("missing mock HTTP request");
        check(&mut req);
        req.respond(
            tiny_http::Response::from_string(response.to_string()).with_status_code(status),
        )
        .unwrap();
    });
    (base, worker)
}

fn header<'a>(req: &'a tiny_http::Request, field: &'static str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.equiv(field))
        .map(|h| h.value.as_str())
}

#[test]
fn resend_posts_bilingual_mail_and_rejects_http_errors() {
    const KEY: &str = "re_test_key";
    const FROM: &str = "DMRun <sender@example.com>";
    const TO: &str = "player@example.com";
    for (status, purpose) in [(200, "register"), (422, "reset"), (503, "reset")] {
        let (base, worker) = mock_http(status, json!({"id":"test"}), move |req| {
            assert_eq!(req.method(), &tiny_http::Method::Post);
            assert_eq!(req.url(), "/emails");
            assert_eq!(header(req, "Authorization"), Some("Bearer re_test_key"));
            assert_eq!(header(req, "Content-Type"), Some("application/json"));
            let body: Value = serde_json::from_reader(req.as_reader()).unwrap();
            assert_eq!(body["from"], FROM);
            assert_eq!(body["to"], json!([TO]));
            let subject = body["subject"].as_str().unwrap();
            if purpose == "register" {
                assert!(subject.contains("邮箱验证码") && subject.contains("Email verification"));
            } else {
                assert!(subject.contains("密码重置") && subject.contains("Password reset"));
            }
            for part in ["text", "html"] {
                let content = body[part].as_str().unwrap();
                assert!(
                    content.contains("012345")
                        && content.contains("15 分钟")
                        && content.contains("15 minutes")
                );
            }
        });
        let mailer = Mailer::resend(&format!("{base}///"), FROM, KEY.into()).unwrap();
        let result = mailer.send(TO, purpose, "012345");
        worker.join().unwrap();
        assert_eq!(result.is_ok(), status == 200);
    }
    assert!(Mailer::resend("https://api.resend.com", "sender@example.com", KEY.into()).is_ok());
    assert!(Mailer::resend("file:///tmp", FROM, KEY.into()).is_err());
    assert!(Mailer::resend(
        "https://api.resend.com",
        "Name\r\n <sender@example.com>",
        KEY.into()
    )
    .is_err());
    assert!(Mailer::resend("https://api.resend.com", FROM, "secret\r\n".into()).is_err());
}

#[test]
fn reserved_file_reloads_and_survives_transient_errors() {
    use std::fs::{self, File, FileTimes};
    use std::time::{Duration, SystemTime};
    let (dir, mut auth) = fixture(false);
    let path = dir.path().join("reserved.txt");
    let update = |contents: &[u8], seconds| {
        fs::write(&path, contents).unwrap();
        File::open(&path)
            .unwrap()
            .set_times(
                FileTimes::new()
                    .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)),
            )
            .unwrap();
    };
    update(b"  Was Reserved  \n# NotReserved\n", 60);
    auth.reserved = Some(reserved::ReservedKeys::open(path.clone()).unwrap());
    assert_eq!(
        post(&auth, "register", account("a@example.com", "Was Reserved")),
        Err(TAKEN)
    );
    assert!(post(&auth, "register", account("b@example.com", "NotReserved")).is_ok());

    update(b"  New-Key  # added while running\n", 120);
    assert_eq!(
        post(&auth, "register", account("c@example.com", "New Key")),
        Err(TAKEN)
    );
    assert!(post(&auth, "register", account("d@example.com", "Was Reserved")).is_ok());
    update(b"\xff", 180);
    assert_eq!(
        post(&auth, "register", account("e@example.com", "New Key")),
        Err(TAKEN)
    );
    fs::remove_file(&path).unwrap();
    assert_eq!(
        post(&auth, "register", account("f@example.com", "New Key")),
        Err(TAKEN)
    );
}

fn feedback_user(
    subject: &str,
    ckey: Option<&str>,
    address: Option<&str>,
    verified: bool,
    banned: bool,
) -> Value {
    json!({"user":{"id":subject, "display_name":"Feedback Player", "email":address,
        "ss13_ckey":ckey, "ss13_ckey_verified":verified, "is_banned":banned}})
}

fn mock_feedback(auth: &mut Auth, status: u16, user: Value) -> std::thread::JoinHandle<()> {
    let (base, worker) = mock_http(status, user, |req| {
        assert_eq!(req.method(), &tiny_http::Method::Get);
        assert_eq!(req.url(), "/feedback/api/auth/me");
        assert_eq!(
            header(req, "Cookie"),
            Some("tg_feedback_session=mock_session")
        );
        assert_eq!(header(req, "Accept"), Some("application/json"));
    });
    auth.feedback = Some(
        sso::Feedback::new(
            &format!("{base}/feedback/api/auth/me"),
            "/feedback/dmrun-sso".into(),
            "/feedback/".into(),
            "/play/".into(),
            None,
        )
        .unwrap(),
    );
    worker
}

const COOKIES: &str = "unrelated=abc; tg_feedback_session=mock_session; other=def";

fn callback(auth: &Auth) -> String {
    auth.feedback_redirect([COOKIES].into_iter()).unwrap()
}

#[test]
fn feedback_callback_and_exchange_use_the_browser_session_payload() {
    let (dir, mut auth) = fixture(true);
    let path = dir.path().join("reserved.txt");
    std::fs::write(&path, "Returning User\n").unwrap();
    auth.reserved = Some(reserved::ReservedKeys::open(path).unwrap());
    let feedback = mock_feedback(
        &mut auth,
        200,
        feedback_user("first", Some(" Returning_User "), None, true, false),
    );
    let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", http.server_addr());
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..5 {
                let req = http
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
                    .unwrap();
                super::handle_http_request(req, Some(&auth), |r| r.remote_addr().map(|a| a.ip().to_string()).unwrap_or_else(|| "127.0.0.1".into()));
            }
        });
        let agent = ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .redirects(0)
            .build();
        let cfg: Value = serde_json::from_reader(
            agent
                .get(&format!("{base}/auth/config"))
                .call()
                .unwrap()
                .into_reader(),
        )
        .unwrap();
        assert_eq!(cfg["sso"]["enabled"], true);
        assert_eq!(cfg["sso"]["entry_url"], "/feedback/dmrun-sso");
        assert_eq!(cfg["sso"]["login_url"], "/feedback/");
        let url = format!("{base}/auth/sso/feedback");
        let missing = agent.get(&url).set("Cookie", "other=token").call().unwrap();
        assert_eq!(missing.status(), 302);
        assert_eq!(
            missing.header("Location"),
            Some("/play/#sso-error=not_logged_in")
        );
        assert_eq!(missing.header("Cache-Control"), Some("no-store"));
        let redirect = agent.get(&url).set("Cookie", COOKIES).call().unwrap();
        assert_eq!(redirect.status(), 302);
        assert_eq!(redirect.header("Cache-Control"), Some("no-store"));
        assert_eq!(redirect.header("Referrer-Policy"), Some("no-referrer"));
        let code = redirect
            .header("Location")
            .unwrap()
            .strip_prefix("/play/#sso-code=")
            .unwrap();
        assert!(unhex::<32>(code).is_some());

        let exchange = || {
            agent
                .post(&format!("{base}/auth/sso/exchange"))
                .set("Content-Type", "application/json")
                .send_string(&json!({"code":code}).to_string())
        };
        let payload: Value = serde_json::from_reader(exchange().unwrap().into_reader()).unwrap();
        assert_eq!(payload["ckey"], "returninguser");
        assert_eq!(payload["key"], "returninguser");
        assert_eq!(payload["email_verified"], false);
        assert!(payload["email"].is_null());
        let token = payload["session_token"].as_str().unwrap();
        assert_eq!(auth.game_key(token).unwrap(), "returninguser");
        assert!(matches!(exchange(), Err(ureq::Error::Status(401, _))));
    });
    feedback.join().unwrap();

    let feedback = mock_feedback(
        &mut auth,
        200,
        feedback_user("first", Some("returninguser"), None, true, false),
    );
    assert!(callback(&auth).starts_with("/play/#sso-code="));
    feedback.join().unwrap();
    let feedback = mock_feedback(
        &mut auth,
        200,
        feedback_user("second", Some("returninguser"), None, true, false),
    );
    assert_eq!(callback(&auth), "/play/#sso-error=ckey_conflict");
    feedback.join().unwrap();
}

#[test]
fn feedback_rejects_invalid_users_and_upstream_errors() {
    let (_dir, mut auth) = fixture(false);
    for (status, body, error) in [
        (200, json!({"user":null}), "not_logged_in"),
        (
            200,
            feedback_user("one", Some("user"), None, false, false),
            "ckey_unverified",
        ),
        (
            200,
            feedback_user("one", Some("  _- "), None, true, false),
            "ckey_unverified",
        ),
        (
            200,
            feedback_user("one", None, None, true, false),
            "ckey_unverified",
        ),
        (
            200,
            feedback_user("one", Some("user"), None, true, true),
            "banned",
        ),
        (200, json!({}), "upstream_error"),
        (302, json!({"user":null}), "upstream_error"),
        (503, json!({"user":null}), "upstream_error"),
    ] {
        let worker = mock_feedback(&mut auth, status, body);
        assert_eq!(callback(&auth), format!("/play/#sso-error={error}"));
        worker.join().unwrap();
    }
    for url in [
        "//elsewhere.example/path",
        "/\\elsewhere.example/path",
        "https://elsewhere.example/",
        "/play/#fragment",
    ] {
        assert!(sso::Feedback::new(
            "http://127.0.0.1:8791/",
            "auth/sso/feedback".into(),
            "/feedback/".into(),
            url.into(),
            None
        )
        .is_err());
    }
}

#[test]
fn feedback_links_only_matching_verified_owners() {
    let (_dir, mut auth) = fixture(true);
    let address = "owner@example.com";
    let mut body = account(address, "Owner");
    body["code"] = json!("012345");
    set_code(&auth, address, "register", "012345", 60);
    let original = post(&auth, "register", body).unwrap();
    for (subject, email, success) in [
        ("attacker", Some("someone@example.com"), false),
        ("owner", Some("Owner@Example.COM"), true),
        ("other", Some(address), false),
        ("owner", None, true),
    ] {
        let worker = mock_feedback(
            &mut auth,
            200,
            feedback_user(subject, Some("owner"), email, true, false),
        );
        let result = callback(&auth);
        worker.join().unwrap();
        if success {
            let code = result.strip_prefix("/play/#sso-code=").unwrap();
            let session = post(&auth, "sso/exchange", json!({"code":code})).unwrap();
            assert_eq!(session["email"], address);
            assert_eq!(session["key"], original["key"]);
            assert_eq!(session["email_verified"], true);
        } else {
            assert_eq!(result, "/play/#sso-error=ckey_conflict");
        }
    }
    let (_dir, mut auth) = fixture(false);
    post(&auth, "register", account(address, "Unverified")).unwrap();
    let worker = mock_feedback(
        &mut auth,
        200,
        feedback_user("subject", Some("unverified"), Some(address), true, false),
    );
    assert_eq!(callback(&auth), "/play/#sso-error=ckey_conflict");
    worker.join().unwrap();
}

#[test]
fn feedback_does_not_take_over_a_hub_only_account() {
    let (_dir, mut auth) = fixture(false);
    let mut native = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
    native.is_guest = false;
    native.key = "Veteran".into();
    native.ckey = "veteran".into();
    let response = auth
        .native_command(".weblogin", &native, true, "127.0.0.1".parse().unwrap())
        .unwrap();
    let code = response.split_whitespace().nth(3).unwrap();
    let session = post(&auth, "byond/redeem", json!({"code":code})).unwrap();
    let worker = mock_feedback(
        &mut auth,
        200,
        feedback_user("other", Some("veteran"), None, true, false),
    );
    assert_eq!(callback(&auth), "/play/#sso-error=ckey_conflict");
    worker.join().unwrap();
    assert_eq!(
        auth.game_key(session["session_token"].as_str().unwrap())
            .unwrap(),
        "Veteran"
    );
}

#[test]
fn feedback_schema_upgrade_preserves_existing_sessions_and_tickets() {
    let (dir, auth) = fixture(false);
    let session = post(&auth, "register", account("player@example.com", "Player")).unwrap();
    let token = session["session_token"].as_str().unwrap();
    let ticket = auth
        .request("byond/link-start", token, &Value::Null, "test")
        .unwrap();
    let db = auth.connect().unwrap();
    db.execute_batch("PRAGMA user_version=0; DROP TABLE sso_links;")
        .unwrap();
    drop(db);
    drop(auth);
    let migrated = Auth::open(dir.path(), false, Some(8382)).unwrap();
    assert_eq!(migrated.game_key(token).unwrap(), "Player");
    let db = migrated.connect().unwrap();
    let ticket_hash = byond::ticket_hash(ticket["code"].as_str().unwrap()).unwrap();
    assert!(db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM byond_link_codes WHERE code_hash=?)",
            [ticket_hash],
            |r| r.get::<_, bool>(0)
        )
        .unwrap());
    assert!(!db
        .prepare("PRAGMA foreign_key_check")
        .unwrap()
        .exists([])
        .unwrap());
    assert_eq!(
        post(&migrated, "register", account("new@example.com", "Player")),
        Err(TAKEN)
    );
}

#[test]
fn sso_unlink_clears_orphan_account_revokes_sessions_and_allows_rebind() {
    let (_dir, mut auth) = fixture(false);

    // Without unlink_secret configured, POST /auth/sso/unlink returns 404.
    let worker = mock_feedback(
        &mut auth,
        200,
        feedback_user("old-subj", Some("RebindUser"), None, true, false),
    );
    let redirect = callback(&auth);
    worker.join().unwrap();
    let code = redirect.strip_prefix("/play/#sso-code=").unwrap();
    let session = post(&auth, "sso/exchange", json!({"code": code})).unwrap();
    let token = session["session_token"].as_str().unwrap().to_owned();
    assert_eq!(auth.game_key(&token).unwrap(), "rebinduser");

    assert_eq!(
        auth.request("sso/unlink", "anything", &json!({"ckey": "rebinduser"}), "127.0.0.1"),
        Err(Error(404, "not_found"))
    );

    // Also mint a pending (unexchanged) SSO code for the same user to verify revocation.
    let worker = mock_feedback(
        &mut auth,
        200,
        feedback_user("old-subj", Some("RebindUser"), None, true, false),
    );
    auth.feedback = Some(auth.feedback.take().unwrap().with_unlink_secret("unlink-secret-123"));
    let pending_redirect = callback(&auth);
    worker.join().unwrap();
    let pending_code = pending_redirect.strip_prefix("/play/#sso-code=").unwrap().to_owned();

    // Validation & auth failures.
    assert_eq!(
        auth.request("sso/unlink", "wrong-secret", &json!({"ckey": "rebinduser"}), "127.0.0.1"),
        Err(DENIED)
    );
    assert_eq!(
        auth.request("sso/unlink", "unlink-secret-123", &json!({}), "127.0.0.1"),
        Err(INVALID)
    );
    assert_eq!(
        auth.request(
            "sso/unlink",
            "unlink-secret-123",
            &json!({"provider": "other-provider", "ckey": "rebinduser"}),
            "127.0.0.1"
        ),
        Err(INVALID)
    );

    // Unlink via HTTP endpoint to cover Authorization Bearer header parsing too.
    let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", http.server_addr());
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..2 {
                let req = http
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
                    .unwrap();
                super::handle_http_request(req, Some(&auth), |_| "127.0.0.1".into());
            }
        });
        let agent = ureq::AgentBuilder::new().try_proxy_from_env(false).build();
        let res: Value = serde_json::from_reader(
            agent
                .post(&format!("{base}/auth/sso/unlink"))
                .set("Authorization", "Bearer unlink-secret-123")
                .set("Content-Type", "application/json")
                .send_string(
                    &json!({"subject": "old-subj", "ckey": "Rebind_User"}).to_string(),
                )
                .unwrap()
                .into_reader(),
        )
        .unwrap();
        assert_eq!(res["ok"], true);
        assert_eq!(res["unlinked"], 1);
        assert_eq!(res["deleted_users"], 1);
        assert_eq!(res["sessions_revoked"], 1);

        // Second call is idempotent 200 OK.
        let repeat: Value = serde_json::from_reader(
            agent
                .post(&format!("{base}/auth/sso/unlink"))
                .set("Authorization", "Bearer unlink-secret-123")
                .set("Content-Type", "application/json")
                .send_string(&json!({"subject": "old-subj"}).to_string())
                .unwrap()
                .into_reader(),
        )
        .unwrap();
        assert_eq!(repeat["ok"], true);
        assert_eq!(repeat["unlinked"], 0);
        assert_eq!(repeat["deleted_users"], 0);
    });

    // Previous session & pending ticket are revoked, and orphan user row is gone.
    assert_eq!(auth.game_key(&token), Err(DENIED));
    assert_eq!(post(&auth, "sso/exchange", json!({"code": pending_code})), Err(DENIED));
    assert!(!auth.owns_ckey("rebinduser"));

    // A new SSO subject with the same ckey can now log in cleanly without ckey_conflict!
    let worker = mock_feedback(
        &mut auth,
        200,
        feedback_user("new-subj", Some("RebindUser"), None, true, false),
    );
    let new_redirect = callback(&auth);
    worker.join().unwrap();
    let new_code = new_redirect.strip_prefix("/play/#sso-code=").unwrap();
    let new_session = post(&auth, "sso/exchange", json!({"code": new_code})).unwrap();
    assert_eq!(new_session["ckey"], "rebinduser");

    // And the old subject with a brand-new ckey can also log in cleanly.
    let worker = mock_feedback(
        &mut auth,
        200,
        feedback_user("old-subj", Some("OtherCkey"), None, true, false),
    );
    let other_redirect = callback(&auth);
    worker.join().unwrap();
    let other_code = other_redirect.strip_prefix("/play/#sso-code=").unwrap();
    let other_session = post(&auth, "sso/exchange", json!({"code": other_code})).unwrap();
    assert_eq!(other_session["ckey"], "otherckey");
}

#[test]
fn sso_unlink_on_merged_passport_account_allows_single_relink() {
    let (_dir, mut auth) = fixture(false);
    let (hub_pair, _, hub_pub) = gen_ed25519();
    auth.passport = Some(ed25519::HubPassport::new(hub_pub, None));

    // 1. User first logs in via Community SSO.
    let worker = mock_feedback(
        &mut auth,
        200,
        feedback_user("orig-subj", Some("MergedAce"), None, true, false),
    );
    let redirect = callback(&auth);
    worker.join().unwrap();
    let code = redirect.strip_prefix("/play/#sso-code=").unwrap();
    let sso_session = post(&auth, "sso/exchange", json!({"code": code})).unwrap();
    let sso_token = sso_session["session_token"].as_str().unwrap().to_owned();

    // 2. Same player also logs in via BYOND-verified DMRun Passport, merging onto the user row
    //    (sets byond_ckey = "mergedace" and inserts a dmrun-passport sso_links entry).
    let t = now();
    let passport = mint_passport(
        &hub_pair,
        &json!({
            "iss": "https://hub.example",
            "sub": "hub-42",
            "key": "MergedAce",
            "ckey": "mergedace",
            "byond_verified": true,
            "byond_ckey": "mergedace",
            "byond_display_key": "MergedAce",
            "email": null,
            "email_verified": false,
            "iat": t - 5,
            "exp": t + 300,
        }),
    );
    let pp_session = post(&auth, "passport/exchange", json!({"passport": passport})).unwrap();
    assert_eq!(pp_session["ckey"], "mergedace");

    // 3. Unlink the community-sso binding: user row must be preserved (has byond_ckey + passport),
    //    sessions revoked, and one-time sso_relinks row recorded.
    auth.feedback = Some(auth.feedback.take().unwrap().with_unlink_secret("merge-secret"));
    let res = auth
        .request(
            "sso/unlink",
            "merge-secret",
            &json!({"subject": "orig-subj", "ckey": "mergedace"}),
            "127.0.0.1",
        )
        .unwrap();
    assert_eq!(res["unlinked"], 1);
    assert_eq!(res["deleted_users"], 0);
    assert!(auth.owns_ckey("mergedace"));
    assert_eq!(auth.game_key(&sso_token), Err(DENIED));

    // 4. New community-sso subject for the same ckey cleanly re-links and consumes sso_relinks.
    let worker = mock_feedback(
        &mut auth,
        200,
        feedback_user("new-subj", Some("MergedAce"), None, true, false),
    );
    let relink_redirect = callback(&auth);
    worker.join().unwrap();
    let relink_code = relink_redirect.strip_prefix("/play/#sso-code=").unwrap();
    let relink_session = post(&auth, "sso/exchange", json!({"code": relink_code})).unwrap();
    assert_eq!(relink_session["ckey"], "mergedace");

    // 5. A third un-unlinked subject must still be blocked with ckey_conflict!
    let worker = mock_feedback(
        &mut auth,
        200,
        feedback_user("third-subj", Some("MergedAce"), None, true, false),
    );
    assert_eq!(callback(&auth), "/play/#sso-error=ckey_conflict");
    worker.join().unwrap();
}

#[test]
fn sso_custom_cookie_name_is_forwarded_to_upstream() {
    let (_dir, mut auth) = fixture(false);
    let (base, worker) = mock_http(
        200,
        feedback_user("custom-1", Some("CookiePlayer"), None, true, false),
        |req| {
            assert_eq!(
                header(req, "Cookie"),
                Some("community_session=custom_tok")
            );
        },
    );
    auth.feedback = Some(
        sso::Feedback::new(
            &format!("{base}/api/me"),
            "/auth/sso/feedback".into(),
            "/login/".into(),
            "/play/".into(),
            None,
        )
        .unwrap()
        .with_cookie_name("community_session"),
    );
    // Old default cookie name must be ignored.
    assert_eq!(
        auth.feedback_redirect(["tg_feedback_session=wrong"].into_iter())
            .unwrap(),
        "/play/#sso-error=not_logged_in"
    );
    let ok = auth
        .feedback_redirect(["other=1; community_session=custom_tok".into()].into_iter())
        .unwrap();
    worker.join().unwrap();
    assert!(ok.starts_with("/play/#sso-code="));
}

#[test]
fn byond_one_click_web_sessions_complete_bind_and_mint_hub_sso() {
    let (_dir, auth) = fixture(false);
    let ip = "198.51.100.12";
    let peer: std::net::IpAddr = ip.parse().unwrap();

    // 1. One-click BYOND login: pending -> native Hub verification -> polled session token.
    let started = auth.byond_web_start("login", None, ip).unwrap();
    let sid = started["session_id"].as_str().unwrap();
    assert_eq!(auth.byond_web_poll(sid, ip).unwrap()["status"], "pending");
    assert_eq!(auth.byond_web_poll(sid, "198.51.100.99"), Err(DENIED));

    let mut native = dmrun_protocol::byond_auth::ParsedAuth::anonymous_guest();
    native.is_guest = false;
    native.key = "OneClickPlayer".into();
    native.ckey = "oneclickplayer".into();
    let chat = auth.byond_web_complete_native(&native, true, peer).unwrap();
    assert!(chat.contains("oneclickplayer"));

    let polled = auth.byond_web_poll(sid, ip).unwrap();
    assert_eq!(polled["status"], "ok");
    let token = polled["session"]["session_token"].as_str().unwrap();
    assert_eq!(polled["session"]["byond_ckey"], "oneclickplayer");

    // 2. Hub SSO code is scoped to server_id and single-use.
    let sso_code = auth.hub_mint_sso(token, "station-alpha-dmrun").unwrap();
    assert_eq!(auth.hub_exchange_sso("other-server", &sso_code), Err(DENIED));
    let exchanged = auth.hub_exchange_sso("station-alpha-dmrun", &sso_code).unwrap();
    assert_eq!(exchanged["ckey"], "oneclickplayer");
    assert_eq!(exchanged["byond_ckey"], "oneclickplayer");
    assert_eq!(auth.hub_exchange_sso("station-alpha-dmrun", &sso_code), Err(DENIED));

    // 3. One-click BYOND link on an email account binds byond_ckey & blocks conflicts.
    let email_reg = post(&auth, "register", account("linker@example.com", "LinkerKey")).unwrap();
    let link_token = email_reg["session_token"].as_str().unwrap();
    let link_start = auth.byond_web_start("link", Some(link_token), ip).unwrap();
    let link_sid = link_start["session_id"].as_str().unwrap();

    // Conflict against already-claimed BYOND key must fail cleanly.
    let _ = auth.byond_web_complete_native(&native, true, peer);
    assert_eq!(auth.byond_web_poll(link_sid, ip).unwrap()["status"], "error");

    // Linking a fresh BYOND ckey succeeds.
    let link_start2 = auth.byond_web_start("link", Some(link_token), ip).unwrap();
    let link_sid2 = link_start2["session_id"].as_str().unwrap();
    native.key = "BrandNewByond".into();
    native.ckey = "brandnewbyond".into();
    auth.byond_web_complete_native(&native, true, peer).unwrap();
    let linked = auth.byond_web_poll(link_sid2, ip).unwrap();
    assert_eq!(linked["status"], "ok");
    assert_eq!(linked["byond_ckey"], "brandnewbyond");
}

fn gen_ed25519() -> (ring::signature::Ed25519KeyPair, String, [u8; 32]) {
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let pubkey: [u8; 32] = pair.public_key().as_ref().try_into().unwrap();
    (pair, hex(&pubkey), pubkey)
}

fn sign_tofu(pair: &ring::signature::Ed25519KeyPair, ckey: &str, nonce: &str) -> String {
    let msg = format!("dmrun-tofu-v1\n{ckey}\n{nonce}");
    hex(pair.sign(msg.as_bytes()).as_ref())
}

fn mint_passport(pair: &ring::signature::Ed25519KeyPair, payload: &Value) -> String {
    let payload_b64 = ed25519::encode_base64url_nopad(payload.to_string().as_bytes());
    let signing_input = format!("dmrp1.{payload_b64}");
    let sig_b64 = ed25519::encode_base64url_nopad(pair.sign(signing_input.as_bytes()).as_ref());
    format!("{signing_input}.{sig_b64}")
}

#[test]
fn tofu_ed25519_happy_path_relogin_impersonation_and_hijack_protection() {
    let dir = tempfile::tempdir().unwrap();
    // Pubkey mode works with ZERO mail configuration and zero external servers.
    let mut auth = Auth::open_with_mode(dir.path(), AuthMode::Pubkey, None).unwrap();
    assert!(!auth.verify_email);
    assert!(auth.pubkey_enabled());
    // Email endpoints are disabled in pubkey-only mode.
    assert_eq!(
        post(&auth, "register", account("a@example.com", "EmailUser")),
        Err(Error(404, "not_found"))
    );

    let (alice_pair, alice_pub, _) = gen_ed25519();
    let (mallory_pair, mallory_pub, _) = gen_ed25519();

    // 1. Happy path: challenge -> sign -> verify -> session works with game_key & /auth/me.
    let chal = post(
        &auth,
        "pubkey/challenge",
        json!({"key": "Alice Space", "pubkey": alice_pub}),
    )
    .unwrap();
    assert_eq!(chal["expires_in"], 60);
    assert_eq!(chal["ckey"], "alicespace");
    let nonce = chal["nonce"].as_str().unwrap();
    assert_eq!(nonce.len(), 64);

    let sig = sign_tofu(&alice_pair, "alicespace", nonce);
    let session = post(
        &auth,
        "pubkey/verify",
        json!({
            "key": "Alice Space",
            "pubkey": alice_pub,
            "nonce": nonce,
            "signature": sig,
        }),
    )
    .unwrap();
    assert_eq!(session["ckey"], "alicespace");
    assert_eq!(session["key"], "Alice Space");
    assert!(session["email"].is_null());
    assert_eq!(session["email_verified"], true);
    let token1 = session["session_token"].as_str().unwrap();
    assert_eq!(auth.game_key(token1).unwrap(), "Alice Space");
    let me = auth.request("me", token1, &Value::Null, "test").unwrap();
    assert_eq!(me["ckey"], "alicespace");

    // 2. Nonce replay rejected (401 invalid_credentials).
    assert_eq!(
        post(
            &auth,
            "pubkey/verify",
            json!({
                "key": "Alice Space",
                "pubkey": alice_pub,
                "nonce": nonce,
                "signature": sig,
            }),
        ),
        Err(DENIED)
    );

    // 3. Re-login with same keypair succeeds and reuses same user row.
    let chal2 = post(
        &auth,
        "pubkey/challenge",
        json!({"key": "Alice Space", "pubkey": alice_pub.to_ascii_uppercase()}),
    )
    .unwrap();
    let nonce2 = chal2["nonce"].as_str().unwrap();
    let sig2 = sign_tofu(&alice_pair, "alicespace", nonce2);
    let session2 = post(
        &auth,
        "pubkey/verify",
        json!({
            "key": "Alice Space",
            "pubkey": alice_pub,
            "nonce": nonce2,
            "signature": sig2,
        }),
    )
    .unwrap();
    assert_eq!(session2["ckey"], "alicespace");
    let token2 = session2["session_token"].as_str().unwrap();
    assert_ne!(token1, token2);
    assert_eq!(auth.game_key(token2).unwrap(), "Alice Space");
    let user_count: i64 = auth
        .connect()
        .unwrap()
        .query_row("SELECT count(*) FROM users WHERE ckey='alicespace'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(user_count, 1);

    // 4. Impersonation with a different Ed25519 key rejected (401 invalid_credentials).
    let chal_imp = post(
        &auth,
        "pubkey/challenge",
        json!({"key": "Alice Space", "pubkey": mallory_pub}),
    )
    .unwrap();
    let nonce_imp = chal_imp["nonce"].as_str().unwrap();
    let sig_imp = sign_tofu(&mallory_pair, "alicespace", nonce_imp);
    assert_eq!(
        post(
            &auth,
            "pubkey/verify",
            json!({
                "key": "Alice Space",
                "pubkey": mallory_pub,
                "nonce": nonce_imp,
                "signature": sig_imp,
            }),
        ),
        Err(DENIED)
    );

    // 5. Expired nonce rejected (401 invalid_credentials).
    let chal_exp = post(
        &auth,
        "pubkey/challenge",
        json!({"key": "Alice Space", "pubkey": alice_pub}),
    )
    .unwrap();
    let nonce_exp = chal_exp["nonce"].as_str().unwrap();
    auth.tofu_challenges.expire(nonce_exp);
    let sig_exp = sign_tofu(&alice_pair, "alicespace", nonce_exp);
    assert_eq!(
        post(
            &auth,
            "pubkey/verify",
            json!({
                "key": "Alice Space",
                "pubkey": alice_pub,
                "nonce": nonce_exp,
                "signature": sig_exp,
            }),
        ),
        Err(DENIED)
    );

    // 6. Tampered signature rejected (401 invalid_credentials).
    let chal_bad = post(
        &auth,
        "pubkey/challenge",
        json!({"key": "Alice Space", "pubkey": alice_pub}),
    )
    .unwrap();
    let nonce_bad = chal_bad["nonce"].as_str().unwrap();
    let mut bad_sig = sign_tofu(&alice_pair, "alicespace", nonce_bad).into_bytes();
    bad_sig[0] = if bad_sig[0] == b'0' { b'1' } else { b'0' };
    assert_eq!(
        post(
            &auth,
            "pubkey/verify",
            json!({
                "key": "Alice Space",
                "pubkey": alice_pub,
                "nonce": nonce_bad,
                "signature": String::from_utf8(bad_sig).unwrap(),
            }),
        ),
        Err(DENIED)
    );

    // 7. Same keypair may also claim a second free ckey without getting stuck.
    let chal_alt = post(
        &auth,
        "pubkey/challenge",
        json!({"key": "Alice Alt", "pubkey": alice_pub}),
    )
    .unwrap();
    let nonce_alt = chal_alt["nonce"].as_str().unwrap();
    let sig_alt = sign_tofu(&alice_pair, "alicealt", nonce_alt);
    let session_alt = post(
        &auth,
        "pubkey/verify",
        json!({
            "key": "Alice Alt",
            "pubkey": alice_pub,
            "nonce": nonce_alt,
            "signature": sig_alt,
        }),
    )
    .unwrap();
    assert_eq!(session_alt["ckey"], "alicealt");

    // 8. TOFU cannot hijack reserved keys (SQLite or file) or existing email accounts (409).
    auth.connect()
        .unwrap()
        .execute("INSERT INTO reserved_keys VALUES ('legacyhero')", [])
        .unwrap();
    let reserved_path = dir.path().join("reserved.txt");
    std::fs::write(&reserved_path, "File Reserved\n").unwrap();
    auth.reserved = Some(reserved::ReservedKeys::open(reserved_path).unwrap());

    for blocked_name in ["Legacy Hero", "File Reserved"] {
        let c = post(
            &auth,
            "pubkey/challenge",
            json!({"key": blocked_name, "pubkey": mallory_pub}),
        )
        .unwrap();
        let n = c["nonce"].as_str().unwrap();
        let ckey = c["ckey"].as_str().unwrap();
        let s = sign_tofu(&mallory_pair, ckey, n);
        assert_eq!(
            post(
                &auth,
                "pubkey/verify",
                json!({"key": blocked_name, "pubkey": mallory_pub, "nonce": n, "signature": s}),
            ),
            Err(TAKEN)
        );
    }

    // In email-verify mode with allow_pubkey=true, TOFU still works AND cannot hijack email accounts.
    let (_dir2, mut email_auth) = fixture(true);
    // Disabled by default in email mode -> 403 pubkey_disabled.
    assert_eq!(
        post(
            &email_auth,
            "pubkey/challenge",
            json!({"key": "EmailOwner", "pubkey": alice_pub}),
        ),
        Err(Error(403, "pubkey_disabled"))
    );
    email_auth.allow_pubkey = true;
    set_code(&email_auth, "owner@example.com", "register", "112233", 60);
    let mut reg = account("owner@example.com", "Email Owner");
    reg["code"] = json!("112233");
    post(&email_auth, "register", reg).unwrap();

    let c = post(
        &email_auth,
        "pubkey/challenge",
        json!({"key": "Email Owner", "pubkey": mallory_pub}),
    )
    .unwrap();
    let n = c["nonce"].as_str().unwrap();
    let s = sign_tofu(&mallory_pair, "emailowner", n);
    assert_eq!(
        post(
            &email_auth,
            "pubkey/verify",
            json!({"key": "Email Owner", "pubkey": mallory_pub, "nonce": n, "signature": s}),
        ),
        Err(TAKEN)
    );

    // Fresh TOFU user works even under email-verify mode (sso_links + email_verified=1).
    let c2 = post(
        &email_auth,
        "pubkey/challenge",
        json!({"key": "Fresh Tofu", "pubkey": alice_pub}),
    )
    .unwrap();
    let n2 = c2["nonce"].as_str().unwrap();
    let s2 = sign_tofu(&alice_pair, "freshtofu", n2);
    let sess = post(
        &email_auth,
        "pubkey/verify",
        json!({"key": "Fresh Tofu", "pubkey": alice_pub, "nonce": n2, "signature": s2}),
    )
    .unwrap();
    assert_eq!(
        email_auth
            .game_key(sess["session_token"].as_str().unwrap())
            .unwrap(),
        "Fresh Tofu"
    );
}

#[test]
fn offline_hub_passport_exchange_verifies_and_enforces_conflicts() {
    let (_dir, mut auth) = fixture(true);
    let (hub_pair, _hub_pub_hex, hub_pub) = gen_ed25519();
    let (rogue_pair, _, _) = gen_ed25519();

    // Without DMRUN_HUB_PUBLIC_KEY configured -> 404.
    assert_eq!(
        post(&auth, "passport/exchange", json!({"passport": "dmrp1.a.b"})),
        Err(Error(404, "not_found"))
    );

    auth.passport = Some(ed25519::HubPassport::new_with_policy(
        hub_pub,
        Some("https://hub.dmrun.example".into()),
        ed25519::PassportCkeyPolicy::Plain,
    ));
    let t = now();

    // 1. Happy path: offline verify -> creates user + sso_links -> returns session working under email-verify.
    let valid = mint_passport(
        &hub_pair,
        &json!({
            "iss": "https://hub.dmrun.example",
            "sub": "hub-user-101",
            "key": "Void Navigator",
            "ckey": "voidnavigator",
            "email": "nav@example.com",
            "email_verified": true,
            "iat": t - 5,
            "exp": t + 300,
        }),
    );
    let session = post(&auth, "passport/exchange", json!({"passport": valid})).unwrap();
    assert_eq!(session["ckey"], "voidnavigator");
    assert_eq!(session["key"], "Void Navigator");
    let token = session["session_token"].as_str().unwrap();
    assert_eq!(auth.game_key(token).unwrap(), "Void Navigator");

    // Second exchange for same passport subject reuses same user row cleanly.
    let session2 = post(&auth, "passport/exchange", json!({"passport": valid})).unwrap();
    assert_eq!(session2["ckey"], "voidnavigator");
    let count: i64 = auth
        .connect()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM sso_links WHERE provider='dmrun-passport' AND subject='https://hub.dmrun.example:hub-user-101'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);

    // 2. Tampered signature rejected (401).
    let mut bad = valid.clone().into_bytes();
    let tail = bad.last_mut().unwrap();
    *tail = if *tail == b'a' { b'b' } else { b'a' };
    assert_eq!(
        post(
            &auth,
            "passport/exchange",
            json!({"passport": String::from_utf8(bad).unwrap()}),
        ),
        Err(DENIED)
    );

    // 3. Wrong signing key rejected (401).
    let rogue = mint_passport(
        &rogue_pair,
        &json!({
            "iss": "https://hub.dmrun.example",
            "sub": "hub-user-999",
            "key": "Rogue Key",
            "ckey": "roguekey",
            "email": null,
            "email_verified": false,
            "iat": t - 5,
            "exp": t + 300,
        }),
    );
    assert_eq!(
        post(&auth, "passport/exchange", json!({"passport": rogue})),
        Err(DENIED)
    );

    // 4. Expired passport rejected (401).
    let expired = mint_passport(
        &hub_pair,
        &json!({
            "iss": "https://hub.dmrun.example",
            "sub": "hub-user-102",
            "key": "Expired User",
            "ckey": "expireduser",
            "email": null,
            "email_verified": false,
            "iat": t - 600,
            "exp": t - 1,
        }),
    );
    assert_eq!(
        post(&auth, "passport/exchange", json!({"passport": expired})),
        Err(DENIED)
    );

    // 5. Wrong issuer rejected (401).
    let wrong_iss = mint_passport(
        &hub_pair,
        &json!({
            "iss": "https://other-hub.example",
            "sub": "hub-user-103",
            "key": "Wrong Issuer",
            "ckey": "wrongissuer",
            "email": null,
            "email_verified": false,
            "iat": t - 5,
            "exp": t + 300,
        }),
    );
    assert_eq!(
        post(&auth, "passport/exchange", json!({"passport": wrong_iss})),
        Err(DENIED)
    );

    // 6. Another Hub subject trying to claim an already-owned ckey gets 409 ckey_conflict.
    let hijack = mint_passport(
        &hub_pair,
        &json!({
            "iss": "https://hub.dmrun.example",
            "sub": "hub-user-attacker",
            "key": "Void Navigator",
            "ckey": "voidnavigator",
            "email": "attacker@example.com",
            "email_verified": true,
            "iat": t - 5,
            "exp": t + 300,
        }),
    );
    assert_eq!(
        post(&auth, "passport/exchange", json!({"passport": hijack})),
        Err(Error(409, "ckey_conflict"))
    );

    // 7. Verified email owner links cleanly while mismatched email is rejected with 409 ckey_conflict.
    set_code(&auth, "ver@example.com", "register", "654321", 60);
    let mut reg = account("ver@example.com", "Verified Captain");
    reg["code"] = json!("654321");
    post(&auth, "register", reg).unwrap();

    let mismatch_email = mint_passport(
        &hub_pair,
        &json!({
            "iss": "https://hub.dmrun.example",
            "sub": "hub-user-other",
            "key": "Verified Captain",
            "ckey": "verifiedcaptain",
            "email": "someone-else@example.com",
            "email_verified": true,
            "iat": t - 5,
            "exp": t + 300,
        }),
    );
    assert_eq!(
        post(&auth, "passport/exchange", json!({"passport": mismatch_email})),
        Err(Error(409, "ckey_conflict"))
    );

    let matching_email = mint_passport(
        &hub_pair,
        &json!({
            "iss": "https://hub.dmrun.example",
            "sub": "hub-user-real",
            "key": "Verified Captain",
            "ckey": "verifiedcaptain",
            "email": "VER@example.com",
            "email_verified": true,
            "iat": t - 5,
            "exp": t + 300,
        }),
    );
    let linked_session = post(&auth, "passport/exchange", json!({"passport": matching_email})).unwrap();
    assert_eq!(linked_session["email"], "ver@example.com");
    assert_eq!(linked_session["key"], "Verified Captain");
}

#[test]
fn auth_config_exposes_pubkey_passport_and_mode_flags_over_http() {
    // mode() accepts legacy, email, email-verify, pubkey and rejects unknown values.
    for valid in ["legacy", "email", "email-verify", "pubkey"] {
        let args = vec!["--auth-mode".into(), valid.into()];
        assert_eq!(mode(&args, None).unwrap(), valid);
    }
    assert!(mode(&["--auth-mode=unknown".into()], None).is_err());

    // Default config(None) -> legacy, allow_guest=true, pubkey_auth=false, no passport_hub.
    let cfg_none = config(None);
    assert_eq!(cfg_none["mode"], "legacy");
    assert_eq!(cfg_none["allow_guest"], true);
    assert_eq!(cfg_none["pubkey_auth"], false);
    assert!(cfg_none.get("passport_hub").is_none());

    // Legacy mode with optional pubkey + passport keeps mode="legacy" & allow_guest=true.
    let dir = tempfile::tempdir().unwrap();
    let mut legacy_opt = Auth::open_with_mode(dir.path(), AuthMode::Legacy, None).unwrap();
    legacy_opt.allow_pubkey = true;
    let (hub_pair, _, hub_pub) = gen_ed25519();
    legacy_opt.passport = Some(ed25519::HubPassport::new(
        hub_pub,
        Some("https://cf-hub.example".into()),
    ));
    let cfg_legacy = config(Some(&legacy_opt));
    assert_eq!(cfg_legacy["mode"], "legacy");
    assert_eq!(cfg_legacy["allow_guest"], true);
    assert_eq!(cfg_legacy["pubkey_auth"], true);
    assert_eq!(cfg_legacy["passport_hub"]["enabled"], true);
    assert_eq!(cfg_legacy["passport_hub"]["issuer"], "https://cf-hub.example");
    assert_eq!(cfg_legacy["passport_hub"]["ckey_policy"], "namespace");
    assert_eq!(cfg_legacy["passport_hub"]["ckey_suffix"], "@dmrun");

    // Pubkey mode -> mode="pubkey", allow_guest=false, pubkey_auth=true.
    let dir2 = tempfile::tempdir().unwrap();
    let mut pubkey_auth = Auth::open_with_mode(dir2.path(), AuthMode::Pubkey, None).unwrap();
    pubkey_auth.passport = Some(ed25519::HubPassport::new(hub_pub, None));
    let cfg_pubkey = config(Some(&pubkey_auth));
    assert_eq!(cfg_pubkey["mode"], "pubkey");
    assert_eq!(cfg_pubkey["allow_guest"], false);
    assert_eq!(cfg_pubkey["pubkey_auth"], true);
    assert_eq!(cfg_pubkey["passport_hub"]["enabled"], true);
    assert!(cfg_pubkey["passport_hub"]["issuer"].is_null());
    assert_eq!(cfg_pubkey["passport_hub"]["ckey_policy"], "namespace");
    assert_eq!(cfg_pubkey["passport_hub"]["ckey_suffix"], "@dmrun");

    // End-to-end HTTP test for GET /auth/config, POST /auth/pubkey/*, POST /auth/passport/exchange.
    let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", http.server_addr());
    let (alice_pair, alice_pub, _) = gen_ed25519();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..4 {
                let req = http
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
                    .unwrap();
                super::handle_http_request(req, Some(&legacy_opt), |_| "127.0.0.1".into());
            }
        });
        let agent = ureq::AgentBuilder::new().try_proxy_from_env(false).build();
        let cfg: Value = serde_json::from_reader(
            agent.get(&format!("{base}/auth/config")).call().unwrap().into_reader(),
        )
        .unwrap();
        assert_eq!(cfg["mode"], "legacy");
        assert_eq!(cfg["pubkey_auth"], true);
        assert_eq!(cfg["passport_hub"]["enabled"], true);
        assert_eq!(cfg["passport_hub"]["ckey_policy"], "namespace");
        assert_eq!(cfg["passport_hub"]["ckey_suffix"], "@dmrun");

        let chal: Value = serde_json::from_reader(
            agent
                .post(&format!("{base}/auth/pubkey/challenge"))
                .set("Content-Type", "application/json")
                .send_string(&json!({"key": "HttpTofu", "pubkey": alice_pub}).to_string())
                .unwrap()
                .into_reader(),
        )
        .unwrap();
        let nonce = chal["nonce"].as_str().unwrap();
        let sig = sign_tofu(&alice_pair, "httptofu", nonce);
        let verified: Value = serde_json::from_reader(
            agent
                .post(&format!("{base}/auth/pubkey/verify"))
                .set("Content-Type", "application/json")
                .send_string(
                    &json!({
                        "key": "HttpTofu",
                        "pubkey": alice_pub,
                        "nonce": nonce,
                        "signature": sig,
                    })
                    .to_string(),
                )
                .unwrap()
                .into_reader(),
        )
        .unwrap();
        assert_eq!(verified["ckey"], "httptofu");
        assert!(legacy_opt.owns_ckey("httptofu"));

        let t = now();
        let passport = mint_passport(
            &hub_pair,
            &json!({
                "iss": "https://cf-hub.example",
                "sub": "u-http-1",
                "key": "HttpPassport",
                "ckey": "httppassport",
                "email": null,
                "email_verified": false,
                "iat": t - 5,
                "exp": t + 300,
            }),
        );
        let exchanged: Value = serde_json::from_reader(
            agent
                .post(&format!("{base}/auth/passport/exchange"))
                .set("Content-Type", "application/json")
                .send_string(&json!({"passport": passport}).to_string())
                .unwrap()
                .into_reader(),
        )
        .unwrap();
        assert_eq!(exchanged["ckey"], "httppassport@dmrun");
        assert_eq!(
            legacy_opt
                .game_key(exchanged["session_token"].as_str().unwrap())
                .unwrap(),
            "HttpPassport@dmrun"
        );
    });
}
