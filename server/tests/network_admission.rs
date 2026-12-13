// Shim both upgrade paths through one live world. Limits and game-visible
// identities must agree before and after a connection is released.
use std::{net::{TcpListener, TcpStream}, process::{Child, Command, Stdio}, thread, time::{Duration, Instant}};
use tungstenite::{client::IntoClientRequest, Error, Message, WebSocket};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
}

fn ws(port: u16, key: &str, header: Option<(&str, &str)>) -> Result<WebSocket<TcpStream>, Error> {
    let mut req = format!("ws://127.0.0.1:{port}/?key={key}").into_client_request()?;
    if let Some((name, value)) = header {
        req.headers_mut().insert(tungstenite::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    let tcp = TcpStream::connect(("127.0.0.1", port))?;
    tcp.set_read_timeout(Some(Duration::from_secs(5)))?;
    tungstenite::client(req, tcp).map(|(ws, _)| ws).map_err(|e| match e {
        tungstenite::HandshakeError::Failure(e) => e,
        _ => panic!("blocking socket interrupted"),
    })
}

fn address(socket: &mut WebSocket<TcpStream>) -> String {
    loop {
        let Message::Text(text) = socket.read().unwrap() else { continue };
        let msg: serde_json::Value = serde_json::from_str(&text).unwrap();
        if msg["t"] == "msg" {
            if let Some(value) = msg["text"].as_str().and_then(|s| s.strip_prefix("peer=")) {
                return value.into();
            }
        }
    }
}

#[test]
fn shared_limits_and_proxy_identity_cover_http_and_legacy_ws() {
    let reserve = || TcpListener::bind("127.0.0.1:0").unwrap();
    let (a, b) = (reserve(), reserve());
    let (http, legacy) = (a.local_addr().unwrap().port(), b.local_addr().unwrap().port());
    drop((a, b));
    let root = tempfile::tempdir().unwrap();
    let dme = root.path().join("test.dme");
    std::fs::write(&dme, "/mob/Login()\n    src << \"peer=[client.address]\"\n/world/Del()\n    sleep(1)\n    text2file(\"done\", \"closed.txt\")\n").unwrap();
    let mut server = Server(Command::new(env!("CARGO_BIN_EXE_dmrun")).arg("run").arg(dme)
        .args(["--http", &http.to_string(), "--ws", &legacy.to_string(), "--max-players", "2", "--max-conns-per-ip", "1"])
        .env("DMRUN_BEHIND_PROXY", "1").stdout(Stdio::null()).spawn().unwrap());
    let end = Instant::now() + Duration::from_secs(10);
    let mut first = loop {
        match ws(http, "Alice", None) {
            Ok(s) => break s,
            Err(Error::Io(_)) if Instant::now() < end => thread::sleep(Duration::from_millis(20)),
            other => panic!("could not start world: {other:?}"),
        }
    };
    assert_eq!(address(&mut first), "192.0.2.0");
    assert!(matches!(ws(legacy, "Ben", Some(("X-Forwarded-For", "bogus"))), Err(Error::Http(r)) if r.status() == 429));
    let mut second = ws(legacy, "Ben", Some(("X-Forwarded-For", "::1, 2001:db8::1"))).unwrap();
    assert_eq!(address(&mut second), "2001:db8::1");
    assert!(matches!(ws(http, "Cat", Some(("X-Real-IP", "203.0.113.2"))), Err(Error::Http(r)) if r.status() == 429));
    second.close(None).unwrap();
    drop(second);
    let end = Instant::now() + Duration::from_secs(5);
    let mut third = loop {
        match ws(http, "Cat", Some(("X-Real-IP", "203.0.113.2"))) {
            Ok(s) => break s,
            Err(Error::Http(r)) if r.status() == 429 && Instant::now() < end => thread::sleep(Duration::from_millis(20)),
            other => panic!("slot did not reopen: {other:?}"),
        }
    };
    assert_eq!(address(&mut third), "203.0.113.2");
    #[cfg(unix)]
    {
        // SAFETY: only signal our own child, which we have not waited on.
        assert_eq!(unsafe { libc::kill(server.0.id() as _, libc::SIGTERM) }, 0);
        while !matches!(third.read().unwrap(), Message::Close(_)) {}
        assert!(server.0.wait().unwrap().success());
        assert_eq!(std::fs::read_to_string(root.path().join("closed.txt")).unwrap().trim(), "done");
    }
    #[cfg(not(unix))]
    { let _ = &mut server; }
}
