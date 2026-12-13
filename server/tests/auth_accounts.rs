//! Exercise the normal HTTP, native-command and both WebSocket entry points.
//! The named bridge is a headless native client. Its loopback-only offline
//! credential is isolated from the Hub decision tests in byond_native.
use serde_json::{json, Value};
use std::{
    fs,
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn start(dir: &Path, args: &[&str], port: u16, offline: bool) -> Server {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dmrun"));
    cmd.env_remove("DMRUN_SMTP_HOST").env_remove("DMRUN_MAIL_CMD");
    if dir.join("mail-hook").is_file() {
        cmd.env("DMRUN_MAIL_CMD", dir.join("mail-hook"));
    }
    let child = cmd
        .current_dir(dir)
        .args(args)
        .env(
            "DMRUN_BYOND_LINK_ALLOW_UNVERIFIED",
            if offline { "1" } else { "0" },
        )
        .env_remove("DMRUN_AUTH_MODE")
        .env_remove("DMRUN_AUTH_RESERVED_KEYS")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut server = Server(child);
    let end = Instant::now() + Duration::from_secs(10);
    while ureq::get(&format!("http://127.0.0.1:{port}/status"))
        .call()
        .is_err()
    {
        assert!(
            server.0.try_wait().unwrap().is_none() && Instant::now() < end,
            "server failed to start"
        );
        std::thread::sleep(Duration::from_millis(40));
    }
    server
}
fn post(port: u16, path: &str, body: Value, token: &str) -> Value {
    let r = ureq::post(&format!("http://127.0.0.1:{port}/auth/{path}"))
        .set("Content-Type", "application/json")
        .set("Authorization", &format!("Bearer {token}"))
        .send_string(&body.to_string())
        .unwrap();
    assert_eq!(r.header("Cache-Control"), Some("no-store"));
    serde_json::from_reader(r.into_reader()).unwrap()
}
fn socket(port: u16, query: &str) -> WebSocket<TcpStream> {
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(6)))
        .unwrap();
    tungstenite::client(format!("ws://127.0.0.1:{port}/?{query}"), stream)
        .unwrap()
        .0
}
fn until(ws: &mut WebSocket<TcpStream>, select: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if let Message::Text(s) = ws.read().unwrap() {
            let value = serde_json::from_str(&s).unwrap();
            if select(&value) {
                return value;
            }
        }
    }
    panic!("timed out waiting for a game message")
}
fn text(ws: &mut WebSocket<TcpStream>, part: &str) -> String {
    until(ws, |m| {
        m["t"] == "msg" && m["text"].as_str().is_some_and(|s| s.contains(part))
    })["text"]
        .as_str()
        .unwrap()
        .into()
}
fn command(ws: &mut WebSocket<TcpStream>, line: &str) {
    ws.send(Message::Text(
        json!({"t":"command","text":line}).to_string(),
    ))
    .unwrap();
}

#[test]
fn browser_uses_the_session_identity_and_inherits_a_stock_binary_save() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("data")).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/savefile/stock-516.1689.sav"),
        dir.join("data/veteran.sav"),
    )
    .unwrap();
    // Legacy names are reserved when email auth opens this world.
    fs::write(
        dir.join("data/dmrun-accounts.json"),
        r#"{"veteran":"legacy-hash"}"#,
    )
    .unwrap();
    fs::write(dir.join("dmrun.json"), r#"{"auth_mode":"email"}"#).unwrap();
    fs::write(
        dir.join("auth.dme"),
        r#"
/world
    fps = 20
    maxx = 2
    maxy = 2
    maxz = 1
/client
    authenticate = 0
/mob/Login()
    ..()
    var/path = "data/[ckey].sav"
    var/pref = "new"
    if(fexists(path))
        var/savefile/F = new(path)
        F["moved"] >> pref
    if(ckey == "samename")
        text2file("entered", "entered.txt")
    src << "AUTH [key] | [ckey] | [pref]"
"#,
    )
    .unwrap();
    let listeners: Vec<_> = (0..4)
        .map(|_| TcpListener::bind("127.0.0.1:0").unwrap())
        .collect();
    let ports: Vec<_> = listeners
        .iter()
        .map(|l| l.local_addr().unwrap().port())
        .collect();
    drop(listeners);
    let [http, ws, native, bridge] = ports[..] else {
        unreachable!()
    };
    let (h, w, n, b) = (
        http.to_string(),
        ws.to_string(),
        native.to_string(),
        bridge.to_string(),
    );
    let args = [
        "run",
        "auth.dme",
        "--http",
        &h,
        "--ws",
        &w,
        "--byond-native",
        &n,
    ];
    let world = start(dir, &args, http, true);
    let _gateway = start(
        dir,
        &[
            "bridge",
            &format!("byond://127.0.0.1:{native}"),
            "--named",
            "--bind",
            "127.0.0.1",
            "--http",
            &b,
        ],
        bridge,
        false,
    );

    for port in [http, ws] {
        let mut guest = socket(port, "key=Veteran");
        assert_eq!(
            until(&mut guest, |m| m["t"] == "denied")["reason"],
            "session_expired"
        );
    }
    let email = "alice@example.com";
    let response = post(
        http,
        "register",
        json!({"email":email,"password":"fixture pass","key":"Alice"}),
        "",
    );
    let token = response["session_token"].as_str().unwrap();
    let mut browser = socket(ws, &format!("session={token}&key=Veteran"));
    assert!(text(&mut browser, "AUTH Alice | alice | new").contains("alice"));
    let link = post(http, "byond/link-start", json!({}), token);
    let mut seeker = socket(bridge, "key=Veteran");
    text(&mut seeker, "AUTH Veteran");
    command(
        &mut seeker,
        &format!(".byondlink {}", link["code"].as_str().unwrap()),
    );
    text(&mut seeker, "Linked.");
    command(&mut seeker, ".weblogin");
    let line = text(&mut seeker, "Browser login code:");
    let code = line
        .split("Browser login code: ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    let redeemed = post(http, "byond/redeem", json!({"code":code}), "");
    assert_eq!(redeemed["email"], email);
    assert_eq!(redeemed["byond_ckey"], "veteran");
    drop(seeker);

    // A verified name alone cannot take over an unrelated email player's
    // character. The two owners must meet at the same one-time linking code.
    let same = post(
        http,
        "register",
        json!({"email":"same@example.com","key":"Same Name","password":"same fixture pass"}),
        "",
    );
    let link = post(
        http,
        "byond/link-start",
        json!({}),
        same["session_token"].as_str().unwrap(),
    );
    let mut restricted = socket(bridge, "key=SameName");
    text(&mut restricted, "A web account owns this game name.");
    assert!(!dir.join("entered.txt").exists());
    command(&mut restricted, ".weblogin");
    text(&mut restricted, "already claimed");
    command(
        &mut restricted,
        &format!(".byondlink {}", link["code"].as_str().unwrap()),
    );
    text(&mut restricted, "Linked.");
    assert!(!dir.join("entered.txt").exists());
    drop(restricted);
    let mut owner = socket(
        http,
        &format!("session={}", same["session_token"].as_str().unwrap()),
    );
    text(&mut owner, "AUTH SameName | samename");
    assert!(dir.join("entered.txt").is_file());
    drop(owner);
    drop(browser);
    drop(world);
    let _restarted = start(dir, &args, http, false);
    let mut inherited = socket(http, &format!("token={token}&key=Alice"));
    text(
        &mut inherited,
        "AUTH Veteran | veteran | the replacement outgrows the original allocation",
    );
    assert_eq!(
        fs::read_to_string(dir.join("data/dmrun-accounts.json")).unwrap(),
        r#"{"veteran":"legacy-hash"}"#
    );
}

#[test]
#[cfg(unix)]
fn verify_registration_and_reset_with_a_real_mail_hook() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("room.dme"), "/world/fps = 20\n/world/maxx = 1\n/world/maxy = 1\n/world/maxz = 1\n/mob/Login()\n    ..()\n    src << \"ACTIVE [ckey]\"\n").unwrap();
    let hook = dir.join("mail-hook");
    fs::write(&hook, "#!/bin/sh\ncat > delivered.json\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let _server = start(
        dir,
        &[
            "run",
            "room.dme",
            "--http",
            &port.to_string(),
            "--auth-mode",
            "email-verify",
            "--behind-proxy",
        ],
        port,
        false,
    );
    let address = "mail@example.com";
    let send = |purpose: &str| {
        post(
            port,
            "send-code",
            json!({"email":address,"purpose":purpose}),
            "",
        );
        let mail: Value =
            serde_json::from_slice(&fs::read(dir.join("delivered.json")).unwrap()).unwrap();
        assert_eq!(mail["purpose"], purpose);
        assert_eq!(mail["email"], address);
        assert_eq!(mail["code"].as_str().unwrap().len(), 6);
        mail["code"].clone()
    };
    let registration = post(
        port,
        "register",
        json!({"email":address,"password":"first password","key":"MailOwner","code":send("register")}),
        "",
    );
    assert_eq!(registration["email_verified"], true);
    let token = registration["session_token"].as_str().unwrap();
    let mut active = socket(port, &format!("session={token}"));
    text(&mut active, "ACTIVE mailowner");
    // Advance the send cooldown without adding a minute to the gate.
    rusqlite::Connection::open(dir.join("data/dmrun-auth.sqlite"))
        .unwrap()
        .execute(
            "UPDATE attempts SET at=at-61 WHERE bucket LIKE 'send:%'",
            [],
        )
        .unwrap();
    post(
        port,
        "reset-password",
        json!({"email":address,"new_password":"second password","code":send("reset")}),
        "",
    );
    assert_eq!(
        until(&mut active, |m| m["t"] == "denied")["reason"],
        "session_expired"
    );
    let session = post(
        port,
        "login",
        json!({"email":address,"password":"second password"}),
        "",
    );
    assert_ne!(registration["session_token"], session["session_token"]);
}
