//! DreamDaemon 516 live listings. 0xaa replaces a listing, 0xae renews it.
//! Both identify this boot by the same 32-bit ID, including after reconnects.
use super::{connect_stream, invalid, runsub_decrypt, runsub_encrypt};
use md5::{Digest, Md5};
use std::io::{self, Read, Write};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const DEFAULT_UPDATE_DEBOUNCE: Duration = Duration::from_secs(10);

fn md5(text: &str) -> String {
    format!("{:x}", Md5::digest(text.as_bytes()))
}

pub fn listing_password(password: &str) -> String {
    format!("X{}", md5(&format!("hub{password}{}", md5(password))))
}

/// DM-visible hash for an explicitly assigned string, including "".
pub fn hash_hub_password(password: &str) -> String {
    md5(&listing_password(password))
}

pub enum Password<'a> {
    Unset,
    Null,
    Text(&'a str),
}

impl Password<'_> {
    pub fn wire(&self) -> String {
        match self {
            Self::Unset => String::new(),
            Self::Null => format!("X{}", md5("hub")),
            Self::Text(text) => listing_password(text),
        }
    }

    pub fn runtime(&self) -> String {
        match self {
            Self::Text(text) => hash_hub_password(text),
            _ => md5(&self.wire()),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Listing {
    pub hub: String,
    pub password: String,
    pub name: String,
    pub status: String,
    pub port: u16,
    pub players: u32,
    pub game_state: u32,
    pub version: u32,
}

fn string(out: &mut Vec<u8>, value: &str) -> io::Result<()> {
    if value.as_bytes().contains(&0) || value.len() + out.len() >= u16::MAX as usize {
        return Err(invalid("invalid Hub listing string"));
    }
    out.extend_from_slice(value.as_bytes());
    out.push(0);
    Ok(())
}

impl Listing {
    fn record(&self, id: u32, visible: bool, revision: u8) -> io::Result<Vec<u8>> {
        let mut out = id.to_le_bytes().to_vec();
        out.extend([visible as u8, 1]);
        if visible {
            out.extend(u32::from(self.port).to_le_bytes());
            for field in [&self.name, &self.password, &self.status] {
                string(&mut out, field)?;
            }
            out.extend(0u32.to_le_bytes());
            out.extend(self.version.to_le_bytes());
            string(&mut out, &self.hub)?;
            string(&mut out, "default")?;
            // DM version, dedicated daemon, OS (Windows = 1, Linux = 2).
            for n in [516u32, 2, if cfg!(windows) { 1 } else { 2 }] {
                out.extend(n.to_le_bytes());
            }
            string(&mut out, &md5(""))?;
            out.extend(516u32.to_le_bytes());
            out.extend(self.players.to_le_bytes());
            out.push(revision);
            out.extend([0; 3]); // optional host, address and auxiliary string
            out.extend((u32::from(self.game_state == 1) << 1).to_le_bytes());
            out.extend(0u32.to_le_bytes()); // stock sends 0 here with players online too
        }
        Ok(out)
    }
}

fn frame(w: &mut impl Write, kind: u16, data: &[u8]) -> io::Result<()> {
    let size = u16::try_from(data.len()).map_err(|_| invalid("Hub message too large"))?;
    w.write_all(&kind.to_be_bytes())?;
    w.write_all(&size.to_be_bytes())?;
    w.write_all(data)
}

fn read(r: &mut impl Read) -> io::Result<(u16, Vec<u8>)> {
    let mut header = [0; 4];
    r.read_exact(&mut header)?;
    let mut data = vec![0; u16::from_be_bytes([header[2], header[3]]) as usize];
    r.read_exact(&mut data)?;
    Ok((u16::from_be_bytes([header[0], header[1]]), data))
}

fn exchange(address: &str, kind: u16, body: &[u8]) -> io::Result<i8> {
    let mut socket = connect_stream(address, Duration::from_secs(2))?;
    frame(&mut socket, 0x7b, &[4, 2, 0, 0, 2, 0, 0, 0])?;
    let (hello, data) = read(&mut socket)?;
    if hello != 0x42 || data.len() < 20 {
        return Err(invalid("invalid Hub greeting"));
    }
    let key = u32::from_le_bytes(data[12..16].try_into().unwrap());
    frame(&mut socket, 0xdb, &[2, 0, 1, 0, 4, 2, 0x99, 6, 0])?;
    frame(&mut socket, kind, &runsub_encrypt(body, key))?;
    for _ in 0..4 {
        let (kind, body) = read(&mut socket)?;
        if kind == 0xdb {
            continue;
        }
        if kind != 0x43 {
            break;
        }
        let response = runsub_decrypt(&body, key)?;
        if let Some(&code) = response.first() {
            if (code as i8) >= 0 {
                return Ok(code as i8);
            }
        }
        return Err(invalid("Hub declined listing request"));
    }
    Err(invalid("missing Hub listing response"))
}

enum Command {
    Publish(Option<Listing>),
    Stop(mpsc::Sender<()>),
}

struct Publisher {
    tx: mpsc::Sender<Command>,
    last: Option<Listing>,
}

impl Publisher {
    #[cfg(test)]
    fn new(address: String, interval: Duration) -> Self {
        Self::with_debounce(address, interval, Duration::ZERO)
    }

    fn with_debounce(address: String, interval: Duration, debounce: Duration) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || worker(&address, interval, debounce, rx));
        Self { tx, last: None }
    }

    fn update(&mut self, desired: Option<Listing>) {
        if self.last != desired {
            let _ = self.tx.send(Command::Publish(desired.clone()));
            self.last = desired;
        }
    }

    fn stop(self) {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(Command::Stop(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(5));
        }
    }
}

fn worker(address: &str, interval: Duration, debounce: Duration, rx: mpsc::Receiver<Command>) {
    let id = rand::random::<u32>();
    let mut desired: Option<Listing> = None;
    let mut published: Option<Listing> = None;
    let mut revision = 1u8;
    let mut confirmed = false;
    let mut last_publish_at: Option<Instant> = None;
    let mut next_heartbeat_at: Option<Instant> = None;
    let mut pending_publish_at: Option<Instant> = None;
    loop {
        let mut stopping = None;
        let command = if desired.is_none() && published.is_none() {
            match rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => break,
            }
        } else {
            let wait_until = match (pending_publish_at, next_heartbeat_at) {
                (Some(p), Some(h)) => p.min(h),
                (Some(p), None) => p,
                (None, Some(h)) => h,
                (None, None) => Instant::now(),
            };
            let wait = wait_until.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(cmd) => Some(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        };
        for command in command.into_iter().chain(rx.try_iter()) {
            match command {
                Command::Publish(listing) => desired = listing,
                Command::Stop(done) => {
                    stopping = Some(done);
                    desired = None;
                    break;
                }
            }
        }
        let result = (|| -> io::Result<()> {
            if let Some(old) = published.as_ref() {
                if desired
                    .as_ref()
                    .is_none_or(|new| new.hub != old.hub || new.port != old.port)
                {
                    exchange(address, 0xaa, &old.record(id, false, revision)?)?;
                    published = None;
                    confirmed = false;
                    last_publish_at = None;
                    next_heartbeat_at = None;
                    pending_publish_at = None;
                }
            }
            if let Some(listing) = &desired {
                // Stock renews on its own clock, even while the status text keeps changing.
                let mut heartbeat_expired = false;
                if confirmed && next_heartbeat_at.is_some_and(|due| Instant::now() >= due) {
                    let mut ping = id.to_le_bytes().to_vec();
                    ping.extend(listing.players.to_le_bytes());
                    let seconds = exchange(address, 0xae, &ping)?;
                    confirmed = seconds > 0;
                    if confirmed {
                        next_heartbeat_at =
                            Some(Instant::now() + interval.max(Duration::from_secs(seconds as u64)));
                    } else {
                        heartbeat_expired = true;
                        next_heartbeat_at = None;
                    }
                }
                let now = Instant::now();
                if published.as_ref() == Some(listing) {
                    pending_publish_at = None;
                    if next_heartbeat_at.is_some_and(|due| now < due) {
                        return Ok(());
                    }
                } else if !heartbeat_expired && published.is_some() && !debounce.is_zero() {
                    if let Some(last) = last_publish_at {
                        let ready_at = last + debounce;
                        if now < ready_at {
                            if next_heartbeat_at.is_some_and(|due| due <= now) {
                                next_heartbeat_at = None;
                            }
                            pending_publish_at = Some(ready_at);
                            return Ok(());
                        }
                    }
                }
                pending_publish_at = None;
                if published.as_ref() != Some(listing) {
                    revision = if revision >= 127 { 1 } else { revision + 1 };
                }
                let record = listing.record(id, true, revision)?;
                // A lost acknowledgment can still leave a live listing. Retain
                // its identity so a subsequent hide or shutdown withdraws it.
                published = Some(listing.clone());
                confirmed = false;
                last_publish_at = Some(Instant::now());
                exchange(address, 0xaa, &record)?;
                confirmed = true;
                let done_at = Instant::now();
                last_publish_at = Some(done_at);
                if next_heartbeat_at.is_none_or(|due| due <= done_at) {
                    next_heartbeat_at = Some(done_at + interval);
                }
            }
            Ok(())
        })();
        if let Some(done) = stopping {
            let _ = done.send(());
            break;
        }
        if let Err(error) = result {
            eprintln!("[hub] {error}");
            pending_publish_at = None;
            next_heartbeat_at = Some(Instant::now() + interval);
        }
    }
}

static PUBLISHER: OnceLock<Mutex<Option<Publisher>>> = OnceLock::new();

pub fn update(listing: Option<Listing>) {
    if listing.is_none() && PUBLISHER.get().is_none() {
        return;
    }
    let mut publisher = PUBLISHER
        .get_or_init(|| {
            // DM shutdown() calls process::exit. Rust stack guards do not run there.
            unsafe extern "C" {
                fn atexit(callback: extern "C" fn()) -> std::ffi::c_int;
            }
            unsafe {
                atexit(stop);
            }
            Mutex::new(None)
        })
        .lock()
        .unwrap();
    let worker = publisher.get_or_insert_with(|| {
        let address = dmrun_core::settings::env_var("DMRUN_BYOND_HUB_ADDR")
            .ok()
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| "hub.byond.com:6001".into());
        Publisher::with_debounce(address, Duration::from_secs(30), DEFAULT_UPDATE_DEBOUNCE)
    });
    worker.update(listing);
}

pub extern "C" fn stop() {
    if let Some(publisher) = PUBLISHER.get().and_then(|m| m.lock().ok()?.take()) {
        publisher.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn password_vectors_from_dreamdaemon_516_1689() {
        assert_eq!(Password::Unset.runtime(), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(Password::Null.runtime(), "f3071cca9329a2d4e8450a15b8ab85bc");
        assert_eq!(
            hash_hub_password("FixtureSeed"),
            "3ed10ba82b4004ad58863deedc6a2101"
        );
        assert_eq!(
            hash_hub_password("AnotherFixture"),
            "dd7d3d4d18ca80c5222f9a66551ccc11"
        );
        assert_eq!(hash_hub_password(""), "492c074e825fa743544f1d2f98869426");
    }

    #[test]
    fn tcp_hub_register_update_heartbeat_hide_and_shutdown() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = server.local_addr().unwrap().to_string();
        let (tx, rx) = mpsc::channel();
        let hub = std::thread::spawn(move || {
            for _ in 0..6 {
                let (mut peer, _) = server.accept().unwrap();
                peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                assert_eq!(
                    read(&mut peer).unwrap(),
                    (123, vec![4, 2, 0, 0, 2, 0, 0, 0])
                );
                let mut hello = [0; 29];
                let key = 0x9055_7722u32;
                hello[12..16].copy_from_slice(&key.to_le_bytes());
                frame(&mut peer, 66, &hello).unwrap();
                assert_eq!(
                    read(&mut peer).unwrap(),
                    (219, vec![2, 0, 1, 0, 4, 2, 153, 6, 0])
                );
                let (kind, body) = read(&mut peer).unwrap();
                frame(&mut peer, 219, &[]).unwrap();
                frame(&mut peer, 67, &runsub_encrypt(&[30, 0], key)).unwrap();
                tx.send((kind, runsub_decrypt(&body, key).unwrap()))
                    .unwrap();
            }
        });
        let mut world = Listing {
            hub: "Fixture.World".into(),
            password: listing_password("FixtureSeed"),
            name: "FirstName".into(),
            status: "FirstStatus".into(),
            port: 40380,
            players: 0,
            game_state: 0,
            version: 0,
        };
        let mut publisher = Publisher::new(address, Duration::from_millis(180));
        let next = || rx.recv_timeout(Duration::from_secs(4)).unwrap();
        publisher.update(Some(world.clone()));
        let (kind, registration) = next();
        let id = registration[..4].to_vec();
        assert_eq!(kind, 170);
        // Independent plaintext capture from the stock listing serializer.
        let mut expected = id.clone();
        expected.extend_from_slice(
            b"\x01\x01\xbc\x9d\0\0FirstName\0Xd4939a2debc2a28e69f6e347feba283c\0FirstStatus\0",
        );
        expected.extend([0; 8]);
        expected.extend_from_slice(b"Fixture.World\0default\0\x04\x02\0\0\x02\0\0\0");
        expected.extend((if cfg!(windows) { 1u32 } else { 2 }).to_le_bytes());
        expected.extend_from_slice(b"d41d8cd98f00b204e9800998ecf8427e\0\x04\x02\0\0");
        expected.extend([0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(registration, expected);

        world.status = "new status".into();
        world.players = 3;
        publisher.update(Some(world.clone()));
        publisher.update(Some(world.clone()));
        let (kind, update) = next();
        assert_eq!(kind, 170);
        assert_eq!(&update[..4], id);
        assert!(update.windows(11).any(|bytes| bytes == b"new status\0"));
        assert_eq!(update[update.len() - 16..update.len() - 12], 3u32.to_le_bytes());
        assert_eq!(update[update.len() - 4..], 0u32.to_le_bytes());
        let mut heartbeat = id.clone();
        heartbeat.extend(3u32.to_le_bytes());
        assert_eq!(next(), (174, heartbeat));
        publisher.update(None);
        let mut hide = id;
        hide.extend([0, 1]);
        assert_eq!(next(), (170, hide.clone()));
        publisher.update(Some(world));
        let (_, reopened) = next();
        let revision_offset = update.len() - 12;
        assert_eq!(reopened[..revision_offset], update[..revision_offset]);
        assert_eq!(reopened[revision_offset], update[revision_offset] + 1);
        publisher.stop();
        assert_eq!(next(), (170, hide));
        hub.join().unwrap();
    }

    #[test]
    fn heartbeat_keeps_running_while_the_status_changes() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = server.local_addr().unwrap().to_string();
        let (tx, rx) = mpsc::channel();
        let hub = std::thread::spawn(move || loop {
            let (mut peer, _) = server.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            read(&mut peer).unwrap();
            let mut hello = [0; 29];
            hello[12..16].copy_from_slice(&7u32.to_le_bytes());
            frame(&mut peer, 66, &hello).unwrap();
            read(&mut peer).unwrap();
            let (kind, body) = read(&mut peer).unwrap();
            let plain = runsub_decrypt(&body, 7).unwrap();
            frame(&mut peer, 67, &runsub_encrypt(&[1, 0], 7)).unwrap();
            let is_hide = kind == 170 && plain.get(4) == Some(&0);
            let _ = tx.send(kind);
            if is_hide {
                break;
            }
        });
        let mut world = Listing {
            hub: "Fixture.Clock".into(),
            password: listing_password("FixtureSeed"),
            name: "Clock".into(),
            status: String::new(),
            port: 40382,
            players: 5,
            game_state: 0,
            version: 0,
        };
        let mut publisher = Publisher::new(address, Duration::from_millis(200));
        let start = Instant::now();
        let mut tick = 0;
        while start.elapsed() < Duration::from_millis(900) {
            tick += 1;
            world.status = format!("Starting: {tick}");
            publisher.update(Some(world.clone()));
            std::thread::sleep(Duration::from_millis(20));
        }
        publisher.stop();
        hub.join().unwrap();
        let kinds: Vec<u16> = rx.try_iter().collect();
        assert_eq!(kinds[0], 170);
        assert!(kinds.contains(&174), "no heartbeat among {} messages", kinds.len());
    }

    #[test]
    fn debounced_rapid_status_updates_still_emit_heartbeats() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = server.local_addr().unwrap().to_string();
        let (tx, rx) = mpsc::channel();
        let hub = std::thread::spawn(move || loop {
            let (mut peer, _) = server.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            read(&mut peer).unwrap();
            let mut hello = [0; 29];
            hello[12..16].copy_from_slice(&11u32.to_le_bytes());
            frame(&mut peer, 66, &hello).unwrap();
            read(&mut peer).unwrap();
            let (kind, body) = read(&mut peer).unwrap();
            let plain = runsub_decrypt(&body, 11).unwrap();
            frame(&mut peer, 67, &runsub_encrypt(&[1, 0], 11)).unwrap();
            let is_hide = kind == 170 && plain.get(4) == Some(&0);
            let _ = tx.send((kind, plain));
            if is_hide {
                break;
            }
        });
        let mut world = Listing {
            hub: "Fixture.DebouncedClock".into(),
            password: listing_password("FixtureSeed"),
            name: "DebouncedClock".into(),
            status: "Boot".into(),
            port: 40383,
            players: 4,
            game_state: 0,
            version: 0,
        };
        let mut publisher = Publisher::with_debounce(
            address,
            Duration::from_millis(120),
            Duration::from_millis(350),
        );
        let start = Instant::now();
        let mut updates = 0usize;
        while start.elapsed() < Duration::from_millis(650) {
            updates += 1;
            world.status = format!("Tick: {updates}");
            publisher.update(Some(world.clone()));
            std::thread::sleep(Duration::from_millis(25));
        }
        publisher.stop();
        hub.join().unwrap();
        let messages: Vec<(u16, Vec<u8>)> = rx.try_iter().collect();
        assert_eq!(messages[0].0, 170);
        assert!(
            messages.iter().any(|(kind, _)| *kind == 174),
            "expected at least one 0xae heartbeat during debounced status updates: {:?}",
            messages.iter().map(|(k, _)| *k).collect::<Vec<_>>()
        );
        let visible_updates = messages
            .iter()
            .filter(|(kind, body)| *kind == 170 && body.get(4) == Some(&1))
            .count();
        assert!(
            visible_updates < updates / 2,
            "expected debounce to coalesce updates ({visible_updates} sent out of {updates})"
        );
    }

    #[test]
    fn expired_heartbeat_during_debounce_reregisters_immediately() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = server.local_addr().unwrap().to_string();
        let (tx, rx) = mpsc::channel();
        let hub = std::thread::spawn(move || {
            let mut expired_once = false;
            loop {
                let (mut peer, _) = server.accept().unwrap();
                peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                read(&mut peer).unwrap();
                let mut hello = [0; 29];
                let key = 0x5544_3322u32;
                hello[12..16].copy_from_slice(&key.to_le_bytes());
                frame(&mut peer, 66, &hello).unwrap();
                read(&mut peer).unwrap();
                let (kind, body) = read(&mut peer).unwrap();
                let plain = runsub_decrypt(&body, key).unwrap();
                let reply_seconds: u8 = if kind == 174 && !expired_once {
                    expired_once = true;
                    0
                } else {
                    30
                };
                frame(&mut peer, 67, &runsub_encrypt(&[reply_seconds, 0], key)).unwrap();
                let is_hide = kind == 170 && plain.get(4) == Some(&0);
                let _ = tx.send((kind, plain, Instant::now()));
                if is_hide {
                    break;
                }
            }
        });
        let mut world = Listing {
            hub: "Fixture.Expire".into(),
            password: listing_password("FixtureSeed"),
            name: "ExpireWorld".into(),
            status: "Initial".into(),
            port: 40384,
            players: 2,
            game_state: 0,
            version: 0,
        };
        let debounce = Duration::from_secs(3);
        let mut publisher =
            Publisher::with_debounce(address, Duration::from_millis(120), debounce);

        publisher.update(Some(world.clone()));
        let (kind, _, _) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(kind, 170);

        // Queue a status update that falls inside the 3s debounce window.
        world.status = "DuringDebounce".into();
        publisher.update(Some(world.clone()));

        // Wait for the 0xae heartbeat which the mock server expires (seconds = 0).
        let (kind, _, expired_at) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(kind, 174);

        // Must re-register immediately via 0xaa (bypassing the 3s debounce window and not busy-spinning).
        let (kind, reregistered, reregistered_at) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(kind, 170);
        assert!(reregistered.windows(15).any(|w| w == b"DuringDebounce\0"));
        assert!(
            reregistered_at.saturating_duration_since(expired_at) < Duration::from_millis(600),
            "re-registration waited for debounce instead of running immediately"
        );

        // Confirm no extra messages flood after re-registration.
        assert!(rx.recv_timeout(Duration::from_millis(80)).is_err());

        publisher.stop();
        let (kind, hide, _) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(kind, 170);
        assert_eq!(&hide[4..], &[0, 1]);
        hub.join().unwrap();
    }

    #[test]
    fn revision_wraps_from_127_to_1() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = server.local_addr().unwrap().to_string();
        let (tx, rx) = mpsc::channel();
        let hub = std::thread::spawn(move || loop {
            let (mut peer, _) = server.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            read(&mut peer).unwrap();
            let mut hello = [0; 29];
            let key = 0x2233_4455u32;
            hello[12..16].copy_from_slice(&key.to_le_bytes());
            frame(&mut peer, 66, &hello).unwrap();
            read(&mut peer).unwrap();
            let (kind, body) = read(&mut peer).unwrap();
            let plain = runsub_decrypt(&body, key).unwrap();
            frame(&mut peer, 67, &runsub_encrypt(&[30, 0], key)).unwrap();
            let is_hide = kind == 170 && plain.get(4) == Some(&0);
            let _ = tx.send((kind, plain));
            if is_hide {
                break;
            }
        });
        let mut world = Listing {
            hub: "Fixture.Rev".into(),
            password: listing_password("FixtureSeed"),
            name: "RevWorld".into(),
            status: String::new(),
            port: 40385,
            players: 1,
            game_state: 0,
            version: 0,
        };
        let mut publisher = Publisher::new(address, Duration::from_secs(30));
        let mut revisions = Vec::with_capacity(128);
        for i in 1..=128u32 {
            world.status = format!("s{i}");
            publisher.update(Some(world.clone()));
            let (kind, payload) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(kind, 170);
            revisions.push(payload[payload.len() - 12]);
        }
        assert_eq!(revisions[0], 2);
        assert_eq!(revisions[124], 126);
        assert_eq!(revisions[125], 127);
        assert_eq!(revisions[126], 1);
        assert_eq!(revisions[127], 2);
        assert!(revisions.iter().all(|&r| (1..=127).contains(&r)));

        publisher.stop();
        let (kind, hide) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(kind, 170);
        assert_eq!(&hide[4..], &[0, 1]);
        hub.join().unwrap();
    }

    #[test]
    fn rapid_player_count_bursts_coalesce_while_lifecycle_transitions_stay_immediate() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = server.local_addr().unwrap().to_string();
        let (tx, rx) = mpsc::channel();
        let hub = std::thread::spawn(move || {
            for _ in 0..5 {
                let (mut peer, _) = server.accept().unwrap();
                peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                assert_eq!(
                    read(&mut peer).unwrap(),
                    (123, vec![4, 2, 0, 0, 2, 0, 0, 0])
                );
                let mut hello = [0; 29];
                let key = 0x1020_3040u32;
                hello[12..16].copy_from_slice(&key.to_le_bytes());
                frame(&mut peer, 66, &hello).unwrap();
                assert_eq!(
                    read(&mut peer).unwrap(),
                    (219, vec![2, 0, 1, 0, 4, 2, 153, 6, 0])
                );
                let (kind, body) = read(&mut peer).unwrap();
                frame(&mut peer, 219, &[]).unwrap();
                frame(&mut peer, 67, &runsub_encrypt(&[30, 0], key)).unwrap();
                tx.send((kind, runsub_decrypt(&body, key).unwrap()))
                    .unwrap();
            }
        });

        let mut world = Listing {
            hub: "Fixture.Burst".into(),
            password: listing_password("FixtureSeed"),
            name: "BurstWorld".into(),
            status: "Starting".into(),
            port: 40381,
            players: 0,
            game_state: 0,
            version: 0,
        };
        let debounce = Duration::from_millis(250);
        let mut publisher =
            Publisher::with_debounce(address, Duration::from_secs(10), debounce);

        // 1. Initial publish is immediate (does not wait for debounce).
        let t0 = Instant::now();
        publisher.update(Some(world.clone()));
        let (kind, initial) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(kind, 170);
        assert!(
            t0.elapsed() < debounce,
            "initial publish must not wait for debounce"
        );
        assert_eq!(initial[initial.len() - 4..], 0u32.to_le_bytes());

        // 2. Rapid burst of 12 player-count & status changes coalesces into 1 Hub exchange.
        for players in 1..=12u32 {
            world.players = players;
            world.status = format!("Players: {players}");
            publisher.update(Some(world.clone()));
            std::thread::sleep(Duration::from_millis(5));
        }
        // Still inside debounce window: nothing sent yet.
        assert!(rx.recv_timeout(Duration::from_millis(40)).is_err());

        // After debounce window elapses: exactly ONE coalesced update carrying final players=12.
        let (kind, coalesced) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(kind, 170);
        assert_eq!(coalesced[coalesced.len() - 16..coalesced.len() - 12], 12u32.to_le_bytes());
        assert!(coalesced.windows(12).any(|w| w == b"Players: 12\0"));

        // 3. Visibility hide immediately after a publish bypasses debounce.
        let hide_start = Instant::now();
        publisher.update(None);
        let (kind, hide) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(kind, 170);
        assert_eq!(&hide[4..], &[0, 1]);
        assert!(
            hide_start.elapsed() < debounce,
            "hide unpublish must bypass debounce"
        );

        // 4. Re-open after hide is also immediate.
        let reopen_start = Instant::now();
        publisher.update(Some(world));
        let (kind, reopened) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(kind, 170);
        assert_eq!(reopened[reopened.len() - 16..reopened.len() - 12], 12u32.to_le_bytes());
        assert!(
            reopen_start.elapsed() < debounce,
            "re-open publish must bypass debounce"
        );

        // 5. Shutdown immediately unpublishes.
        let stop_start = Instant::now();
        publisher.stop();
        let (kind, stop_hide) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(kind, 170);
        assert_eq!(&stop_hide[4..], &[0, 1]);
        assert!(
            stop_start.elapsed() < debounce,
            "shutdown unpublish must bypass debounce"
        );
        hub.join().unwrap();
    }
}
