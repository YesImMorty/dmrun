//! End-to-end loopback HTTP + UDP integration tests for [`dmrun_ss14::server::Ss14Server`].
//!
//! Drives a complete simulated `OpenDreamClient` over real loopback TCP HTTP
//! (`/status`, `/info`, `/manifest.txt`, `/download` with `Rsc/<id>`) and real
//! loopback UDP Lidgren (both guest mode and X25519 + XChaCha20-Poly1305
//! authenticated mode against a loopback mock auth server) through every
//! RobustToolbox `299.2.2` + `OpenDreamShared` message into `InGame` and clean disconnect.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use dmrun_ss14::crypto::{auth_hash_b64url, seal_to_public_key, NetEncryption};
use dmrun_ss14::http::{AuthMode, DOWNLOAD_FLAG_PRECOMPRESSED, MANIFEST_HEADER_LINE};
use dmrun_ss14::lidgren::fragment::FragmentReassembler;
use dmrun_ss14::lidgren::packet::{decode_datagram, LidgrenFrame, NetDeliveryMethod, NetMessageType};
use dmrun_ss14::lidgren::{
    encode_connect_frame, encode_connection_established_frame, encode_disconnect_frame,
    DEFAULT_APP_ID,
};
use dmrun_ss14::netser::{MappedStrings, NetSerReader};
use dmrun_ss14::opendream::{
    decompress_appearances, AddClientImageEvent, AddScreenObjectEvent, AllVerbsEvent,
    AnimationEvent, AtomClickedEvent, ClickParams, ClientImageTarget, ClientObjectReference,
    DreamAppearance, DreamMobSightComponentState, DreamParticlesComponentState, ExecuteVerbEvent,
    GeneratorDistribution, GeneratorNum, MsgAckLoadInterface, MsgAllAppearances,
    MsgBrowseResource, MsgBrowseResourceRequest, MsgBrowseResourceResponse, MsgFtp, MsgLink,
    MsgLoadInterface, MsgLookupResource, MsgLookupResourceResponse, MsgNotifyResourceUpdate,
    MsgOutput, MsgPromptResponse, MsgRequestResource, MsgResource, MsgSelectStatPanel, MsgTopic,
    MsgUpdateClientInfo, NewAppearancesEvent, ParticleData, ParticleVectorGenerator, PromptValue,
    RemoveClientImageEvent, RemoveScreenObjectEvent, SceneAtom, SceneClientImage,
    SceneScreenObject, ScreenLocation, UpdateClientVerbsEvent, VerbInfo,
};
use dmrun_ss14::robust::{
    ComponentState, CvarValue, EyeComponentState, LoginType, MsgConVars, MsgEncryptionRequest,
    MsgEncryptionResponse, MsgEntity, MsgLoginStart, MsgLoginSuccess, MsgMapStrClientHandshake,
    MsgMapStrServerHandshake, MsgMapStrStrings, MsgPlayerList, MsgPlayerListReq, MsgState,
    MsgStateAck, MsgStateRequestFull, MsgStringTableEntries, MsgSyncTimeBase, MsgTransferAckInit,
    MsgTransferInit, Tile,
};
use dmrun_ss14::schema::ProtocolSchema;
use dmrun_ss14::server::{blake2b_256_bytes, Ss14ClientEvent, Ss14Server, Ss14ServerConfig};
use tiny_http::{Header, Response, Server as TinyServer, StatusCode};
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_test_dir(prefix: &str) -> PathBuf {
    let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "dmrun-ss14-{prefix}-{}-{id}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn write_synthetic_client_pack_zip(zip_path: &Path) {
    let file = std::fs::File::create(zip_path).expect("create zip");
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("Assemblies/OpenDreamClient.dll", opts)
        .unwrap();
    zip.write_all(b"MIT-SYNTHETIC-OPENDREAM-CLIENT-DLL").unwrap();
    zip.start_file("Assemblies/OpenDreamShared.dll", opts)
        .unwrap();
    zip.write_all(b"MIT-SYNTHETIC-OPENDREAM-SHARED-DLL").unwrap();
    zip.start_file("Resources/Shaders/default.swsl", opts)
        .unwrap();
    zip.write_all(b"// MIT synthetic shader\n").unwrap();
    zip.finish().unwrap();
}

/// Minimal simulated Lidgren + RobustToolbox client for loopback integration tests.
struct SimClient {
    sock: UdpSocket,
    server_addr: SocketAddr,
    next_seq: u16,
    encryption: Option<NetEncryption>,
    reassembler: FragmentReassembler,
    incoming_data: VecDeque<(NetMessageType, Vec<u8>)>,
    datagrams_received: u64,
    disconnected_reason: Option<String>,
}

fn msg_type_delivery(mt: NetMessageType) -> NetDeliveryMethod {
    match mt {
        NetMessageType::UserUnreliable => NetDeliveryMethod::Unreliable,
        NetMessageType::UserSequenced(_) => NetDeliveryMethod::UnreliableSequenced,
        NetMessageType::UserReliableUnordered => NetDeliveryMethod::ReliableUnordered,
        NetMessageType::UserReliableSequenced(_) => NetDeliveryMethod::ReliableSequenced,
        NetMessageType::UserReliableOrdered(_) => NetDeliveryMethod::ReliableOrdered,
        _ => NetDeliveryMethod::Unreliable,
    }
}

impl SimClient {
    fn connect(server: &mut Ss14Server, server_addr: SocketAddr, uid: i64) -> Self {
        let sock = UdpSocket::bind("127.0.0.1:0").expect("bind client udp");
        sock.set_read_timeout(Some(Duration::from_millis(25)))
            .expect("set timeout");

        let connect = encode_connect_frame(DEFAULT_APP_ID, uid, 0.0, &[]).unwrap();
        sock.send_to(&connect.encode().unwrap(), server_addr)
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut got_resp = false;
        let mut buf = [0u8; 65_536];
        while Instant::now() < deadline && !got_resp {
            let _ = server.poll();
            if let Ok((len, _)) = sock.recv_from(&mut buf) {
                for f in decode_datagram(&buf[..len]).unwrap() {
                    if f.msg_type == NetMessageType::ConnectResponse {
                        got_resp = true;
                    }
                }
            }
        }
        assert!(got_resp, "did not receive Lidgren ConnectResponse");

        let est = encode_connection_established_frame(0.01);
        sock.send_to(&est.encode().unwrap(), server_addr).unwrap();
        // Drive server poll until Connected is registered
        let _ = server.poll();
        thread::sleep(Duration::from_millis(2));
        let _ = server.poll();

        Self {
            sock,
            server_addr,
            next_seq: 0,
            encryption: None,
            reassembler: FragmentReassembler::default(),
            incoming_data: VecDeque::new(),
            datagrams_received: 0,
            disconnected_reason: None,
        }
    }

    fn enable_encryption(&mut self, secret: &[u8; 32]) {
        self.encryption = Some(NetEncryption::new_client(secret));
    }

    fn send_reliable(&mut self, payload: &[u8]) {
        let wire_bytes = if let Some(enc) = self.encryption.as_mut() {
            enc.encrypt(payload).expect("client AEAD encrypt")
        } else {
            payload.to_vec()
        };
        let seq = self.next_seq;
        self.next_seq = (self.next_seq + 1) % 1024;
        let frame = LidgrenFrame::from_bytes(
            NetMessageType::UserReliableOrdered(0),
            seq,
            wire_bytes,
        )
        .unwrap();
        self.sock
            .send_to(&frame.encode().unwrap(), self.server_addr)
            .unwrap();
    }

    fn send_disconnect(&self, reason: &str) {
        let f = encode_disconnect_frame(reason).unwrap();
        self.sock
            .send_to(&f.encode().unwrap(), self.server_addr)
            .unwrap();
    }

    fn pump_inner(&mut self, nonblocking_first: bool) {
        if nonblocking_first {
            self.sock.set_nonblocking(true).unwrap();
        }
        let mut buf = [0u8; 65_536];
        let mut acks: Vec<(u8, u16)> = Vec::new();
        while let Ok((len, _)) = self.sock.recv_from(&mut buf) {
            self.datagrams_received = self.datagrams_received.saturating_add(1);
            let now = Instant::now();
            let frames = decode_datagram(&buf[..len]).expect("decode server datagram");
            for frame in frames {
                match frame.msg_type {
                    NetMessageType::Disconnect => {
                        let reason = if frame.payload_bit_len > 0 {
                            dmrun_ss14::bitbuf::BitReader::with_bit_len(
                                &frame.payload,
                                frame.payload_bit_len as usize,
                            )
                            .and_then(|mut r| r.read_string())
                            .unwrap_or_default()
                        } else {
                            String::new()
                        };
                        self.disconnected_reason = Some(reason);
                    }
                    mt if mt.is_user_data() => {
                        if matches!(
                            mt,
                            NetMessageType::UserReliableOrdered(_)
                                | NetMessageType::UserReliableUnordered
                                | NetMessageType::UserReliableSequenced(_)
                        ) {
                            acks.push((mt.to_u8(), frame.seq));
                        }
                        let raw = if frame.is_fragment {
                            match self
                                .reassembler
                                .insert(&frame.payload, frame.payload_bit_len, now)
                                .unwrap()
                            {
                                Some(reassembled) => reassembled.payload,
                                None => continue,
                            }
                        } else {
                            frame.payload
                        };
                        let plain = if let Some(enc) = self.encryption.as_mut() {
                            enc.decrypt(&raw).expect("client AEAD decrypt")
                        } else {
                            raw
                        };
                        self.incoming_data.push_back((mt, plain));
                    }
                    _ => {}
                }
            }
            // Non-blocking drain after first packet
            self.sock.set_nonblocking(true).unwrap();
        }
        self.sock.set_nonblocking(false).unwrap();
        self.sock
            .set_read_timeout(Some(Duration::from_millis(25)))
            .unwrap();

        if !acks.is_empty() {
            let mut payload = Vec::with_capacity(acks.len() * 3);
            for (orig, seq) in &acks {
                payload.push(*orig);
                payload.extend_from_slice(&seq.to_le_bytes());
            }
            let ack_frame = LidgrenFrame {
                msg_type: NetMessageType::Acknowledge,
                is_fragment: false,
                seq: 0,
                payload_bit_len: (acks.len() * 24) as u16,
                payload,
            };
            let _ = self
                .sock
                .send_to(&ack_frame.encode().unwrap(), self.server_addr);
        }
    }

    fn pump_once(&mut self) {
        self.pump_inner(false);
    }

    fn drain_nonblocking(&mut self) -> usize {
        self.pump_inner(true);
        let n = self.incoming_data.len();
        self.incoming_data.clear();
        n
    }

    fn recv_next_with_msg_type(
        &mut self,
        server: &mut Ss14Server,
        server_events: &mut Vec<Ss14ClientEvent>,
    ) -> (NetMessageType, Vec<u8>) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(msg) = self.incoming_data.pop_front() {
                return msg;
            }
            server_events.extend(server.poll());
            self.pump_once();
        }
        panic!("timed out waiting for server UDP message");
    }

    fn recv_next_with_method(
        &mut self,
        server: &mut Ss14Server,
        server_events: &mut Vec<Ss14ClientEvent>,
    ) -> (NetDeliveryMethod, Vec<u8>) {
        let (mt, data) = self.recv_next_with_msg_type(server, server_events);
        (msg_type_delivery(mt), data)
    }

    fn recv_next(
        &mut self,
        server: &mut Ss14Server,
        server_events: &mut Vec<Ss14ClientEvent>,
    ) -> Vec<u8> {
        self.recv_next_with_method(server, server_events).1
    }

    fn expect_disconnect(&mut self, server: &mut Ss14Server) -> String {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = server.poll();
            self.pump_once();
            if let Some(reason) = self.disconnected_reason.take() {
                return reason;
            }
        }
        panic!("expected server to disconnect client");
    }
}

fn drive_post_login_bootstrap_to_in_game(
    client: &mut SimClient,
    server: &mut Ss14Server,
    schema: &ProtocolSchema,
    server_events: &mut Vec<Ss14ClientEvent>,
) -> MappedStrings {
    // 1. MsgStringTableEntries (all 84 entries)
    let st_raw = client.recv_next(server, server_events);
    let st = MsgStringTableEntries::decode(&st_raw).expect("decode MsgStringTableEntries");
    assert_eq!(st.entries.len(), 84);
    assert_eq!(st.entries[0], (0, "MsgStringTableEntries".to_string()));

    // 2. MsgMapStrServerHandshake
    let hs_raw = client.recv_next(server, server_events);
    let mapstr_hs =
        MsgMapStrServerHandshake::decode(&hs_raw, schema).expect("decode MsgMapStrServerHandshake");
    assert_eq!(mapstr_hs.hash.len(), 32);

    // 3. MsgTransferInit(false)
    let ti_raw = client.recv_next(server, server_events);
    let ti = MsgTransferInit::decode(&ti_raw, schema).expect("decode MsgTransferInit");
    assert_eq!(ti.http_info, None);

    // 4. Client requests mapped strings & acks transfer init
    client.send_reliable(
        &MsgMapStrClientHandshake {
            needs_strings: true,
        }
        .encode(schema)
        .unwrap(),
    );
    client.send_reliable(&MsgTransferAckInit::encode(schema).unwrap());

    // 5. Receive MsgMapStrStrings + MsgSyncTimeBase + MsgConVars
    let pkg_raw = client.recv_next(server, server_events);
    let pkg = MsgMapStrStrings::decode(&pkg_raw, schema).expect("decode MsgMapStrStrings");
    let (dict, hash) = MappedStrings::from_package(&pkg.package).expect("decode mapped strings");
    assert_eq!(hash.as_slice(), mapstr_hs.hash.as_slice());

    let tb_raw = client.recv_next(server, server_events);
    let tb = MsgSyncTimeBase::decode(&tb_raw, schema).expect("decode MsgSyncTimeBase");
    assert!(tb.tick >= 1);

    let cv_raw = client.recv_next(server, server_events);
    let cv = MsgConVars::decode(&cv_raw, schema).expect("decode MsgConVars");
    assert!(cv
        .vars
        .iter()
        .any(|(k, v)| k == "net.tickrate" && *v == CvarValue::Int(20)));
    assert!(
        cv.vars
            .iter()
            .any(|(k, v)| k == "net.max_connections" && matches!(v, CvarValue::Int(n) if *n > 0)),
        "MsgConVars must use RobustToolbox 299.2.2 CVar name 'net.max_connections': {:?}",
        cv.vars
    );
    assert!(
        !cv.vars.iter().any(|(k, _)| k == "net.maxconnections"),
        "MsgConVars must not send typo CVar 'net.maxconnections'"
    );
    assert!(
        !cv.vars.iter().any(|(k, _)| k == "net.predict"),
        "MsgConVars must not send CLIENTONLY CVar 'net.predict'"
    );

    // 6. Client sends MsgPlayerListReq -> receives MsgPlayerList + MsgLoadInterface
    client.send_reliable(&MsgPlayerListReq::encode(schema).unwrap());

    let pl_raw = client.recv_next(server, server_events);
    let pl = MsgPlayerList::decode(&pl_raw, schema).expect("decode MsgPlayerList");
    assert!(!pl.players.is_empty());

    let iface_raw = client.recv_next(server, server_events);
    let _iface = MsgLoadInterface::decode(&iface_raw, schema).expect("decode MsgLoadInterface");

    // 7. Client sends MsgAckLoadInterface -> receives MsgAllAppearances, MsgUpdateClientInfo,
    //    AllVerbsEvent, UpdateClientVerbsEvent
    client.send_reliable(&MsgAckLoadInterface::encode(schema).unwrap());

    let all_apps_raw = client.recv_next(server, server_events);
    let all_apps =
        MsgAllAppearances::decode(&all_apps_raw, schema).expect("decode MsgAllAppearances");
    assert!(
        all_apps.appearances.contains_key(&0),
        "MsgAllAppearances must ALWAYS include id = 0 blank appearance"
    );

    let cinfo_raw = client.recv_next(server, server_events);
    let cinfo =
        MsgUpdateClientInfo::decode(&cinfo_raw, schema).expect("decode MsgUpdateClientInfo");
    assert_eq!(cinfo.icon_size, 32);
    assert_eq!((cinfo.view_x, cinfo.view_y), (15, 15));

    let all_verbs_raw = client.recv_next(server, server_events);
    let all_verbs_ent = MsgEntity::decode(&all_verbs_raw, schema).expect("decode AllVerbs MsgEntity");
    let mut vr = NetSerReader::new(&all_verbs_ent.payload, &dict);
    assert_eq!(
        vr.read_polymorphic_type_id().unwrap(),
        Some(schema.core.all_verbs_event)
    );
    let all_verbs = AllVerbsEvent::decode_body(&mut vr, schema).unwrap();
    assert_eq!(all_verbs.verbs[0].name.as_deref(), Some(".north"));
    assert_eq!(all_verbs.verbs[8].name.as_deref(), Some(".center"));

    let upd_verbs_raw = client.recv_next(server, server_events);
    let upd_verbs_ent =
        MsgEntity::decode(&upd_verbs_raw, schema).expect("decode UpdateClientVerbs MsgEntity");
    let mut ur = NetSerReader::new(&upd_verbs_ent.payload, &dict);
    assert_eq!(
        ur.read_polymorphic_type_id().unwrap(),
        Some(schema.core.update_client_verbs_event)
    );
    let upd_verbs = UpdateClientVerbsEvent::decode_body(&mut ur, schema).unwrap();
    assert!(upd_verbs.verb_ids.len() >= 9);

    dict
}

#[test]
fn full_guest_handshake_http_acz_in_game_state_and_events() {
    let dir = temp_test_dir("guest-e2e");
    let zip_path = dir.join("Content.Client.zip");
    write_synthetic_client_pack_zip(&zip_path);

    let rsc1_bytes = b"DMI-STATIC-TURF-SPRITE-BYTES-0123456789".to_vec();
    let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &zip_path);
    cfg.auth_mode = AuthMode::Optional;
    cfg.status.name = "DMRun SS14 Test Station".into();
    cfg.static_resources = vec![(1, "icons/turf.dmi".into(), rsc1_bytes.clone())];

    let mut server = Ss14Server::start(cfg).expect("start Ss14Server");
    let addr = server.local_addr();
    let schema = server.schema();

    // 1. Verify HTTP /status, /info, /manifest.txt, and /download serving Rsc/1
    let status_text = ureq::get(&format!("http://{addr}/status"))
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    let status_json: serde_json::Value = serde_json::from_str(&status_text).unwrap();
    assert_eq!(status_json["name"], "DMRun SS14 Test Station");
    assert_eq!(status_json["players"], 0);

    let info_text = ureq::get(&format!("http://{addr}/info"))
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    let info_json: serde_json::Value = serde_json::from_str(&info_text).unwrap();
    assert_eq!(info_json["build"]["engine_version"], "299.2.2");
    assert_eq!(info_json["build"]["acz"], true);
    assert_eq!(info_json["auth"]["mode"], "Optional");

    let manifest_txt = ureq::get(&format!("http://{addr}/manifest.txt"))
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    let mut lines = manifest_txt.lines();
    assert_eq!(lines.next(), Some(MANIFEST_HEADER_LINE));
    let manifest_entries: Vec<&str> = lines
        .map(|l| l.split_once(' ').expect("hash path").1)
        .collect();
    let rsc1_idx = manifest_entries
        .iter()
        .position(|&p| p == "Rsc/1")
        .expect("Rsc/1 must be present in ACZ manifest.txt");

    let dl_resp = ureq::post(&format!("http://{addr}/download"))
        .set("X-Robust-Download-Protocol", "1")
        .set("Content-Type", "application/octet-stream")
        .send_bytes(&(rsc1_idx as i32).to_le_bytes())
        .unwrap();
    let mut stream = Vec::new();
    dl_resp.into_reader().read_to_end(&mut stream).unwrap();
    let flags = u32::from_le_bytes(stream[0..4].try_into().unwrap());
    let raw_len = u32::from_le_bytes(stream[4..8].try_into().unwrap()) as usize;
    let downloaded = if flags == DOWNLOAD_FLAG_PRECOMPRESSED {
        let comp_len = u32::from_le_bytes(stream[8..12].try_into().unwrap()) as usize;
        if comp_len > 0 {
            zstd::bulk::decompress(&stream[12..12 + comp_len], raw_len).unwrap()
        } else {
            stream[12..12 + raw_len].to_vec()
        }
    } else {
        stream[8..8 + raw_len].to_vec()
    };
    assert_eq!(downloaded, rsc1_bytes);

    // 2. Connect simulated UDP client as guest and complete entire handshake into InGame
    let mut client = SimClient::connect(&mut server, addr, 1001);
    let mut events = Vec::new();

    client.send_reliable(
        &MsgLoginStart {
            user_name: "GuestAssistant".into(),
            can_auth: false,
            need_pub_key: false,
            encrypt: false,
        }
        .encode(),
    );

    let login_ok_raw = client.recv_next(&mut server, &mut events);
    let login_ok =
        MsgLoginSuccess::decode(&login_ok_raw, true).expect("decode guest MsgLoginSuccess");
    assert_eq!(login_ok.user_name, "guest@GuestAssistant");
    assert_eq!(login_ok.login_type, LoginType::Guest);

    let dict = drive_post_login_bootstrap_to_in_game(&mut client, &mut server, schema, &mut events);

    // Verify server emitted Joined event
    let peer_id = events
        .drain(..)
        .find_map(|ev| match ev {
            Ss14ClientEvent::Joined {
                peer_id,
                username,
                auth_verified,
                ..
            } => {
                assert_eq!(username, "guest@GuestAssistant");
                assert!(!auth_verified);
                Some(peer_id)
            }
            _ => None,
        })
        .expect("server must emit Ss14ClientEvent::Joined");
    assert_eq!(server.in_game_peer_count(), 1);

    // 3. Populate scene (>256B tiles to trigger Zstd MsgState!) + intern new appearances + flush
    let floor_app = server.intern_appearance(DreamAppearance {
        icon: Some(1),
        icon_state: Some("floor".into()),
        ..Default::default()
    });
    let mob_app = server.intern_appearance(DreamAppearance {
        name: "GuestAssistant".into(),
        icon: Some(1),
        icon_state: Some("human".into()),
        ..Default::default()
    });
    {
        let scene = server.scene_mut(peer_id).unwrap();
        for x in 1..=16 {
            for y in 1..=16 {
                scene.set_tile(x, y, Tile::from_appearance_id(floor_app));
            }
        }
        scene.update_eye([8.25, 8.5], mob_app, DreamMobSightComponentState::default());
        scene.upsert_atom(
            100,
            SceneAtom {
                name: "Toolbox".into(),
                position: [9.5, 8.0],
                appearance_id: mob_app,
            },
        );
    }
    assert_eq!(server.flush_all_states().unwrap(), 1);

    // Client receives NewAppearancesEvent (source_tick == 0) strictly BEFORE MsgState!
    let new_app_raw = client.recv_next(&mut server, &mut events);
    let new_app_ent = MsgEntity::decode(&new_app_raw, schema).unwrap();
    assert_eq!(new_app_ent.source_tick, 0);
    let mut nr = NetSerReader::new(&new_app_ent.payload, &dict);
    assert_eq!(
        nr.read_polymorphic_type_id().unwrap(),
        Some(schema.core.new_appearances_event)
    );
    let new_app_ev = NewAppearancesEvent::decode_body(&mut nr).unwrap();
    let unpacked_apps = decompress_appearances(&new_app_ev.data).unwrap();
    assert_eq!(unpacked_apps.len(), 2);

    let state_raw = client.recv_next(&mut server, &mut events);
    let state_msg = MsgState::decode(&state_raw, schema, &dict).expect("decode Zstd MsgState");
    assert_eq!(state_msg.state.from_sequence, 0);
    assert!(state_msg.state.force_send_reliably);
    let initial_ents = state_msg.state.entity_states.as_ref().unwrap();
    assert!(initial_ents.len() >= 4);
    let eye_ent = initial_ents
        .iter()
        .find(|e| e.net_entity == 3)
        .expect("Eye (3) entity in initial full state");
    assert!(
        eye_ent
            .net_components
            .as_ref()
            .unwrap()
            .contains(&schema.components.eye),
        "Eye (3) must advertise EyeComponent NetID {}",
        schema.components.eye
    );
    assert!(
        eye_ent
            .component_changes
            .as_ref()
            .unwrap()
            .iter()
            .any(|ch| ch.net_id == schema.components.eye
                && ch.state == Some(ComponentState::Eye(EyeComponentState::opendream_default()))),
        "Eye (3) must include EyeComponent_AutoState"
    );

    // Idle ticks still emit minimal heartbeat MsgState advancing from_sequence -> to_sequence!
    assert_eq!(server.flush_all_states().unwrap(), 1);
    let hb1_raw = client.recv_next(&mut server, &mut events);
    let hb1 = MsgState::decode(&hb1_raw, schema, &dict).expect("decode heartbeat MsgState 1");
    assert_eq!(hb1.state.from_sequence, state_msg.state.to_sequence);
    assert_eq!(hb1.state.to_sequence, state_msg.state.to_sequence + 1);
    assert!(!hb1.state.force_send_reliably);
    assert!(hb1.state.entity_states.is_none());
    assert!(hb1.state.player_states.is_none());
    assert!(hb1.state.entity_deletions.is_none());

    assert_eq!(server.flush_all_states().unwrap(), 1);
    let hb2_raw = client.recv_next(&mut server, &mut events);
    let hb2 = MsgState::decode(&hb2_raw, schema, &dict).expect("decode heartbeat MsgState 2");
    assert_eq!(hb2.state.from_sequence, hb1.state.to_sequence);
    assert_eq!(hb2.state.to_sequence, hb1.state.to_sequence + 1);
    assert!(hb2.state.entity_states.is_none());

    // Send MsgStateAck and verify server records last_acked_tick
    client.send_reliable(
        &MsgStateAck {
            tick: state_msg.state.to_sequence,
        }
        .encode(schema)
        .unwrap(),
    );
    let _ = server.poll();
    thread::sleep(Duration::from_millis(5));
    let _ = server.poll();
    assert_eq!(
        server.peer(peer_id).unwrap().last_acked_tick(),
        state_msg.state.to_sequence
    );

    // 4. Test LookupResource, RequestResource, BrowseResource, and Output
    client.send_reliable(
        &MsgLookupResource {
            resource_path_or_ref: "icons\\turf.dmi".into(),
        }
        .encode(schema)
        .unwrap(),
    );
    let lresp = MsgLookupResourceResponse::decode(
        &client.recv_next(&mut server, &mut events),
        schema,
    )
    .unwrap();
    assert!(lresp.success);
    assert_eq!(lresp.resource_id, 1);

    client.send_reliable(&MsgRequestResource { resource_id: 1 }.encode(schema).unwrap());
    let rresp = MsgResource::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(rresp.resource_id, 1);
    assert_eq!(rresp.resource_data, rsc1_bytes);

    server
        .send_browse_resource(peer_id, "tgui.js".into(), Arc::from(&b"console.log(1);"[..]))
        .unwrap();
    let bnotice =
        MsgBrowseResource::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(bnotice.filename, "tgui.js");
    client.send_reliable(
        &MsgBrowseResourceRequest {
            filename: "tgui.js".into(),
        }
        .encode(schema)
        .unwrap(),
    );
    let (bdata_mt, bdata_raw) = client.recv_next_with_msg_type(&mut server, &mut events);
    assert_eq!(
        bdata_mt,
        NetMessageType::UserReliableOrdered(1),
        "MsgBrowseResourceResponse must be sent on ReliableOrdered channel 1"
    );
    let bdata = MsgBrowseResourceResponse::decode(&bdata_raw, schema).unwrap();
    assert_eq!(bdata.data, b"console.log(1);");

    server
        .send_output(
            peer_id,
            &MsgOutput {
                value: "你好，空间站！".into(),
                control: None,
            },
        )
        .unwrap();
    let chat = MsgOutput::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(chat.value, "你好，空间站！");

    // 5. Client sends AtomClickedEvent, ExecuteVerbEvent(".north"), MsgTopic, MsgSelectStatPanel, MsgPromptResponse
    let click = AtomClickedEvent {
        clicked_atom: ClientObjectReference::entity(100),
        params: ClickParams {
            icon_x: 16,
            icon_y: 16,
            screen_loc: Some(ScreenLocation::new(8, 8, 16, 16)),
            ..Default::default()
        },
    };
    client.send_reliable(
        &MsgEntity::system_message(state_msg.state.to_sequence, 1, click.encode_payload(schema, &dict))
            .encode(schema)
            .unwrap(),
    );

    let verb = ExecuteVerbEvent {
        arguments: Vec::new(),
        src: ClientObjectReference::CLIENT,
        verb_id: 0, // .north
    };
    client.send_reliable(
        &MsgEntity::system_message(state_msg.state.to_sequence, 2, verb.encode_payload(schema, &dict))
            .encode(schema)
            .unwrap(),
    );

    client.send_reliable(
        &MsgTopic {
            query: "src=[0x10]&action=ping".into(),
        }
        .encode(schema)
        .unwrap(),
    );
    client.send_reliable(
        &MsgSelectStatPanel {
            stat_panel: "Status".into(),
        }
        .encode(schema)
        .unwrap(),
    );
    client.send_reliable(
        &MsgPromptResponse {
            prompt_id: 7,
            value: PromptValue::Text("Confirmed".into()),
        }
        .encode(schema)
        .unwrap(),
    );

    let deadline = Instant::now() + Duration::from_secs(3);
    while events.len() < 5 && Instant::now() < deadline {
        events.extend(server.poll());
        thread::sleep(Duration::from_millis(5));
    }
    assert!(events.iter().any(|e| matches!(e, Ss14ClientEvent::AtomClicked { event, .. } if event == &click)));
    assert!(events.iter().any(|e| matches!(
        e,
        Ss14ClientEvent::ExecuteVerb { verb_name: Some(name), .. } if name == ".north"
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        Ss14ClientEvent::Topic { query, .. } if query == "src=[0x10]&action=ping"
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        Ss14ClientEvent::SelectStatPanel { stat_panel, .. } if stat_panel == "Status"
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        Ss14ClientEvent::PromptResponse { prompt_id: 7, value: PromptValue::Text(t), .. } if t == "Confirmed"
    )));

    // 6. Test MsgStateRequestFull forces a full resync (from_sequence == 0)
    client.send_reliable(
        &MsgStateRequestFull {
            tick: state_msg.state.to_sequence,
            missing_entity: 100,
        }
        .encode(schema)
        .unwrap(),
    );
    thread::sleep(Duration::from_millis(10));
    let _ = server.poll();
    assert_eq!(server.flush_all_states().unwrap(), 1);
    let full_resync = MsgState::decode(&client.recv_next(&mut server, &mut events), schema, &dict)
        .expect("decode full resync MsgState");
    assert_eq!(full_resync.state.from_sequence, 0);
    assert!(full_resync.state.force_send_reliably);

    // 7. Clean disconnect
    client.send_disconnect("Client quitting");
    let mut saw_disc = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while !saw_disc && Instant::now() < deadline {
        for ev in server.poll() {
            if matches!(ev, Ss14ClientEvent::Disconnected { peer_id: p, .. } if p == peer_id) {
                saw_disc = true;
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_disc, "server must emit Ss14ClientEvent::Disconnected");
    assert_eq!(server.in_game_peer_count(), 0);

    server.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn full_authenticated_x25519_xchacha20_encrypted_handshake_and_required_auth_enforcement() {
    let dir = temp_test_dir("auth-e2e");
    let zip_path = dir.join("Content.Client.zip");
    write_synthetic_client_pack_zip(&zip_path);

    // Spawn a loopback mock SS14 auth server
    let expected_uid = Uuid::parse_str("12345678-9abc-4def-8123-456789abcdef").unwrap();
    let auth_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let auth_addr = auth_listener.local_addr().unwrap();
    let auth_srv = Arc::new(TinyServer::from_listener(auth_listener, None).unwrap());
    let (auth_url_tx, auth_url_rx) = mpsc::channel();
    let auth_srv_clone = Arc::clone(&auth_srv);
    let auth_handle = thread::spawn(move || {
        if let Ok(req) = auth_srv_clone.recv() {
            let url = req.url().to_string();
            let _ = auth_url_tx.send(url);
            let body = format!(
                r#"{{
                    "isValid": true,
                    "userData": {{
                        "userName": "SpaceCaptain",
                        "userId": "{expected_uid}",
                        "patronTier": "Robust"
                    }},
                    "connectionData": {{
                        "hwids": ["hwid-alpha-1"],
                        "trust": 0.95
                    }}
                }}"#
            );
            let resp = Response::from_string(body)
                .with_status_code(StatusCode(200))
                .with_header(Header::from_bytes("Content-Type", "application/json").unwrap());
            let _ = req.respond(resp);
        }
    });

    let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &zip_path);
    cfg.auth_mode = AuthMode::Required;
    cfg.auth_server_url = format!("http://{auth_addr}/");

    let mut server = Ss14Server::start(cfg).expect("start authenticated Ss14Server");
    let addr = server.local_addr();
    let schema = server.schema();
    let expected_pub_key = server.keypair().public_key_bytes();

    // 1. Guest connection MUST be rejected when auth_mode == Required
    let mut guest = SimClient::connect(&mut server, addr, 2001);
    guest.send_reliable(
        &MsgLoginStart {
            user_name: "UnauthGuest".into(),
            can_auth: false,
            need_pub_key: false,
            encrypt: false,
        }
        .encode(),
    );
    let reject_reason = guest.expect_disconnect(&mut server);
    assert!(
        reject_reason.to_ascii_lowercase().contains("authentication"),
        "expected auth rejection reason, got {reject_reason:?}"
    );

    // 2. Authenticated + encrypted client completes full X25519 + XChaCha20-Poly1305 handshake!
    let mut client = SimClient::connect(&mut server, addr, 2002);
    let mut events = Vec::new();
    client.send_reliable(
        &MsgLoginStart {
            user_name: "SpaceCaptain".into(),
            can_auth: true,
            need_pub_key: true,
            encrypt: true,
        }
        .encode(),
    );

    let enc_req_raw = client.recv_next(&mut server, &mut events);
    assert_eq!(enc_req_raw[0], 0x00, "MsgEncryptionRequest must start with 0x00");
    let enc_req = MsgEncryptionRequest::decode(&enc_req_raw).expect("decode MsgEncryptionRequest");
    assert_eq!(enc_req.verify_token.len(), 4);
    assert_eq!(enc_req.public_key.as_slice(), &expected_pub_key);

    let shared_secret = [0x77u8; 32];
    let mut plaintext = Vec::with_capacity(36);
    plaintext.extend_from_slice(&shared_secret);
    plaintext.extend_from_slice(&enc_req.verify_token);
    let sealed = seal_to_public_key(&expected_pub_key, &plaintext).unwrap();

    client.send_reliable(
        &MsgEncryptionResponse {
            user_id: expected_uid,
            sealed_data: sealed,
            legacy_hwid: Vec::new(),
        }
        .encode(),
    );

    // Client enables AEAD encryption immediately after sending MsgEncryptionResponse
    client.enable_encryption(&shared_secret);

    // Verify mock auth server received the exact SHA-256 base64url auth hash
    let expected_hash = auth_hash_b64url(&shared_secret, &expected_pub_key);
    let login_ok_raw = client.recv_next(&mut server, &mut events);
    let login_ok =
        MsgLoginSuccess::decode(&login_ok_raw, false).expect("decode encrypted MsgLoginSuccess");
    assert_eq!(login_ok.user_name, "SpaceCaptain");
    assert_eq!(login_ok.user_id, expected_uid);
    assert_eq!(login_ok.patron_tier.as_deref(), Some("Robust"));
    assert_eq!(login_ok.login_type, LoginType::LoggedIn);

    let seen_auth_url = auth_url_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(
        seen_auth_url.contains(&format!("hash={expected_hash}"))
            && seen_auth_url.contains(&format!("userId={expected_uid}")),
        "unexpected hasJoined URL: {seen_auth_url}"
    );

    // Complete entire bootstrap over encrypted XChaCha20-Poly1305 channel!
    let dict = drive_post_login_bootstrap_to_in_game(&mut client, &mut server, schema, &mut events);

    let peer_id = events
        .drain(..)
        .find_map(|ev| match ev {
            Ss14ClientEvent::Joined {
                peer_id,
                username,
                user_id,
                auth_verified,
                hwids,
                ..
            } => {
                assert_eq!(username, "SpaceCaptain");
                assert_eq!(user_id, expected_uid);
                assert!(auth_verified);
                assert_eq!(hwids, vec!["hwid-alpha-1"]);
                Some(peer_id)
            }
            _ => None,
        })
        .expect("server must emit authenticated Joined event");

    // Flush GameState over encrypted transport and verify client decrypts + decodes it
    server
        .scene_mut(peer_id)
        .unwrap()
        .update_eye([5.0, 5.0], 0, DreamMobSightComponentState::default());
    assert_eq!(server.flush_all_states().unwrap(), 1);
    let enc_state_raw = client.recv_next(&mut server, &mut events);
    let enc_state = MsgState::decode(&enc_state_raw, schema, &dict).unwrap();
    assert_eq!(enc_state.state.from_sequence, 0);

    server.shutdown();
    auth_handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_or_empty_client_pack_returns_actionable_build_script_error() {
    let missing = PathBuf::from("/tmp/definitely-nonexistent-ss14-pack-999999.zip");
    let cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &missing);
    let err = match Ss14Server::start(cfg) {
        Ok(_) => panic!("expected error for missing client pack"),
        Err(e) => e,
    };
    let msg = format!("{err:#}");
    assert!(
        msg.contains("tools/ss14-client-pack/build-client-pack.sh"),
        "error should mention build-client-pack.sh, got: {msg}"
    );

    let empty_dir = temp_test_dir("empty-pack");
    let cfg2 = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &empty_dir);
    let err2 = match Ss14Server::start(cfg2) {
        Ok(_) => panic!("expected error for empty client pack dir"),
        Err(e) => e,
    };
    assert!(
        format!("{err2:#}").contains("tools/ss14-client-pack/build-client-pack.sh"),
        "empty dir error should mention build-client-pack.sh"
    );
    let _ = std::fs::remove_dir_all(&empty_dir);
}

#[test]
fn reliable_unordered_resources_batched_tick_browse_dedup_dynamic_update_client_images_particles_and_perf_stats()
{
    let dir = temp_test_dir("opt-features");
    let zip_path = dir.join("opendream_client.zip");
    write_synthetic_client_pack_zip(&zip_path);

    let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &zip_path);
    cfg.auth_mode = AuthMode::Disabled;
    cfg.static_resources = vec![(10, "icons/turf.dmi".into(), b"SYNTHETIC-TURF-DMI".to_vec())];

    let mut server = Ss14Server::start(cfg).expect("start Ss14Server");
    let addr = server.local_addr();
    let schema = server.schema();

    let mut client = SimClient::connect(&mut server, addr, 3001);
    let mut events = Vec::new();
    client.send_reliable(
        &MsgLoginStart {
            user_name: "FeatureTester".into(),
            can_auth: false,
            need_pub_key: false,
            encrypt: false,
        }
        .encode(),
    );
    let _login_ok = client.recv_next(&mut server, &mut events);
    let dict = drive_post_login_bootstrap_to_in_game(&mut client, &mut server, schema, &mut events);
    let peer_id = events
        .drain(..)
        .find_map(|ev| match ev {
            Ss14ClientEvent::Joined { peer_id, .. } => Some(peer_id),
            _ => None,
        })
        .expect("Joined event");

    // 1. ReliableUnordered verification for MsgLookupResourceResponse, MsgResource, MsgFtp, MsgLink
    client.send_reliable(
        &MsgLookupResource {
            resource_path_or_ref: "icons/turf.dmi".into(),
        }
        .encode(schema)
        .unwrap(),
    );
    let (lookup_method, lookup_raw) = client.recv_next_with_method(&mut server, &mut events);
    assert_eq!(lookup_method, NetDeliveryMethod::ReliableUnordered);
    let lookup_resp = MsgLookupResourceResponse::decode(&lookup_raw, schema).unwrap();
    assert_eq!(lookup_resp.resource_id, 10);

    // A DM reference is left to the host, any other unknown path is refused right away
    for (path, answer) in [("[0xc000001]", Some(10)), ("secret/config.txt", None)] {
        client.send_reliable(
            &MsgLookupResource { resource_path_or_ref: path.into() }.encode(schema).unwrap(),
        );
        if answer.is_some() {
            let deadline = Instant::now() + Duration::from_secs(5);
            let asked = loop {
                assert!(Instant::now() < deadline, "ResourceRefLookup event");
                let found = server.poll().into_iter().find_map(|ev| match ev {
                    Ss14ClientEvent::ResourceRefLookup { reference, .. } => Some(reference),
                    _ => None,
                });
                if let Some(reference) = found {
                    break reference;
                }
            };
            server.answer_resource_lookup(peer_id, asked, answer);
        }
        let raw = client.recv_next(&mut server, &mut events);
        let resp = MsgLookupResourceResponse::decode(&raw, schema).unwrap();
        assert_eq!(
            (resp.resource_path_or_ref.as_str(), resp.success, resp.resource_id),
            (path, answer.is_some(), answer.unwrap_or(0))
        );
    }

    client.send_reliable(&MsgRequestResource { resource_id: 10 }.encode(schema).unwrap());
    let (res_method, res_raw) = client.recv_next_with_method(&mut server, &mut events);
    assert_eq!(res_method, NetDeliveryMethod::ReliableUnordered);
    let res_msg = MsgResource::decode(&res_raw, schema).unwrap();
    assert_eq!(res_msg.resource_id, 10);
    assert_eq!(res_msg.resource_data, b"SYNTHETIC-TURF-DMI");

    server.send_ftp(peer_id, 10, "turf.dmi".into()).unwrap();
    let (ftp_method, ftp_raw) = client.recv_next_with_method(&mut server, &mut events);
    assert_eq!(ftp_method, NetDeliveryMethod::ReliableUnordered);
    let ftp = MsgFtp::decode(&ftp_raw, schema).unwrap();
    assert_eq!(ftp.resource_id, 10);
    assert_eq!(ftp.suggested_name, "turf.dmi");

    server
        .send_link(peer_id, "https://example.invalid/ss13".into())
        .unwrap();
    let (link_method, link_raw) = client.recv_next_with_method(&mut server, &mut events);
    assert_eq!(link_method, NetDeliveryMethod::ReliableUnordered);
    let link = MsgLink::decode(&link_raw, schema).unwrap();
    assert_eq!(link.url, "https://example.invalid/ss13");

    // 2. Shared browse_rsc deduplication & hash caching
    let shared_css: Arc<[u8]> = Arc::from(&b"body { color: #0f0; }"[..]);
    let shared_hash = blake2b_256_bytes(&shared_css);
    let dgrams_before_browse = server.perf_stats().datagrams_sent;

    assert!(server
        .send_browse_resource_shared(
            peer_id,
            "tgui.css".into(),
            Arc::clone(&shared_css),
            shared_hash,
        )
        .unwrap());
    let (br_method, br_raw) = client.recv_next_with_method(&mut server, &mut events);
    assert_eq!(br_method, NetDeliveryMethod::ReliableOrdered);
    let br_msg = MsgBrowseResource::decode(&br_raw, schema).unwrap();
    assert_eq!(br_msg.filename, "tgui.css");
    assert_eq!(br_msg.data_hash, shared_hash);
    let dgrams_after_first_browse = server.perf_stats().datagrams_sent;
    assert_eq!(dgrams_after_first_browse, dgrams_before_browse + 1);

    // Repeating with identical content via BOTH send_browse_resource_shared and send_browse_resource
    // must be a 0-byte no-op!
    assert!(!server
        .send_browse_resource_shared(
            peer_id,
            "tgui.css".into(),
            Arc::clone(&shared_css),
            shared_hash,
        )
        .unwrap());
    server
        .send_browse_resource(peer_id, "tgui.css".into(), Arc::clone(&shared_css))
        .unwrap();
    assert_eq!(
        server.perf_stats().datagrams_sent,
        dgrams_after_first_browse,
        "deduped browse_rsc must transmit 0 datagrams"
    );
    assert_eq!(server.perf_stats().browse_rsc_sent, 1);
    assert_eq!(server.perf_stats().browse_rsc_deduped, 2);

    // Changing bytes MUST re-send with updated hash
    let updated_css: Arc<[u8]> = Arc::from(&b"body { color: #ff0; }"[..]);
    server
        .send_browse_resource(peer_id, "tgui.css".into(), Arc::clone(&updated_css))
        .unwrap();
    let br_raw2 = client.recv_next(&mut server, &mut events);
    let br_msg2 = MsgBrowseResource::decode(&br_raw2, schema).unwrap();
    assert_eq!(br_msg2.data_hash, blake2b_256_bytes(&updated_css));
    assert_eq!(server.perf_stats().browse_rsc_sent, 2);

    // 3. Dynamic resource upsert + MsgNotifyResourceUpdate broadcast
    //    Initial insert returns changed=false (no client can have cached this ID yet).
    let dgrams_before_new_dyn = server.perf_stats().datagrams_sent;
    let dyn_v1: Arc<[u8]> = Arc::from(&b"DYNAMIC-ICON-V1"[..]);
    let (dyn_id, changed1) = server
        .upsert_dynamic_resource("dyn/badge.dmi", Arc::clone(&dyn_v1))
        .unwrap();
    assert!(!changed1);
    assert_eq!(server.perf_stats().datagrams_sent, dgrams_before_new_dyn);

    // Re-upserting identical bytes must return changed=false and NOT broadcast
    let (dyn_id_same, changed_noop) = server
        .upsert_dynamic_resource("dyn/badge.dmi", Arc::clone(&dyn_v1))
        .unwrap();
    assert_eq!(dyn_id_same, dyn_id);
    assert!(!changed_noop);
    assert_eq!(server.perf_stats().datagrams_sent, dgrams_before_new_dyn);

    // Upserting new bytes returns changed=true, broadcasts MsgNotifyResourceUpdate, and serves v2
    let dyn_v2: Arc<[u8]> = Arc::from(&b"DYNAMIC-ICON-V2-UPDATED"[..]);
    let (dyn_id2, changed2) = server
        .upsert_dynamic_resource("dyn/badge.dmi", Arc::clone(&dyn_v2))
        .unwrap();
    assert_eq!(dyn_id2, dyn_id);
    assert!(changed2);
    let (notif_method, notif_raw2) = client.recv_next_with_method(&mut server, &mut events);
    assert_eq!(notif_method, NetDeliveryMethod::ReliableOrdered);
    assert_eq!(
        MsgNotifyResourceUpdate::decode(&notif_raw2, schema)
            .unwrap()
            .resource_id,
        dyn_id
    );
    client.send_reliable(
        &MsgRequestResource {
            resource_id: dyn_id,
        }
        .encode(schema)
        .unwrap(),
    );
    let (dyn_res_method, dyn_res_raw) = client.recv_next_with_method(&mut server, &mut events);
    assert_eq!(dyn_res_method, NetDeliveryMethod::ReliableUnordered);
    assert_eq!(
        MsgResource::decode(&dyn_res_raw, schema)
            .unwrap()
            .resource_data,
        b"DYNAMIC-ICON-V2-UPDATED"
    );

    // 4. Batched tick flush: NewAppearancesEvent + MsgState (with DreamParticles) +
    //    AddScreenObjectEvent + AddClientImageEvent all packed together!
    let app_turf = server.intern_appearance(DreamAppearance {
        name: "floor".into(),
        icon: Some(10),
        icon_state: Some("floor".into()),
        ..Default::default()
    });
    let app_atom = server.intern_appearance(DreamAppearance {
        name: "emitter".into(),
        icon: Some(10),
        icon_state: Some("emitter".into()),
        ..Default::default()
    });
    let app_particle_tex = server.intern_appearance(DreamAppearance {
        name: "spark_tex".into(),
        icon: Some(10),
        icon_state: Some("spark".into()),
        ..Default::default()
    });
    let app_hud = server.intern_appearance(DreamAppearance {
        name: "hud".into(),
        icon: Some(10),
        icon_state: Some("hud".into()),
        ..Default::default()
    });
    let app_client_img = server.intern_appearance(DreamAppearance {
        name: "target_halo".into(),
        icon: Some(10),
        icon_state: Some("halo".into()),
        ..Default::default()
    });

    let particles = ParticleData {
        count: 32,
        spawning: 4.0,
        texture_list: vec![app_particle_tex],
        lifespan: Some(GeneratorNum::new(5.0, 15.0, GeneratorDistribution::Uniform)),
        spawn_velocity: Some(ParticleVectorGenerator::Circle {
            low: 1.0,
            high: 4.0,
            distribution: GeneratorDistribution::Uniform,
            prefers_vector3: false,
        }),
        ..Default::default()
    };

    {
        let scene = server.scene_mut(peer_id).unwrap();
        scene.set_tile(2, 2, Tile::from_appearance_id(app_turf));
        scene.upsert_atom(
            10_100,
            SceneAtom {
                name: "ParticleEmitter".into(),
                position: [2.5, 2.5],
                appearance_id: app_atom,
            },
        );
        scene.set_atom_particles(10_100, Some(particles.clone()));
        scene.upsert_screen_object(
            15_001,
            SceneScreenObject {
                name: "HudSlot".into(),
                appearance_id: app_hud,
                screen_location: ScreenLocation::new(1, 1, 0, 0),
            },
        );
        scene.upsert_client_image(
            20_001,
            SceneClientImage {
                name: "TargetHalo".into(),
                appearance_id: app_client_img,
                target: ClientImageTarget::Entity(10_100),
                particles: None,
            },
        );
    }

    let srv_dgrams_before_tick = server.perf_stats().datagrams_sent;
    assert_eq!(server.flush_all_states().unwrap(), 1);
    let srv_dgrams_for_tick = server.perf_stats().datagrams_sent - srv_dgrams_before_tick;
    // 4 logical sub-messages (NewAppearancesEvent, MsgState, AddScreenObjectEvent, AddClientImageEvent)
    // should pack into strictly fewer UDP datagrams than 4!
    assert!(
        srv_dgrams_for_tick < 4,
        "batched tick should coalesce 4 small messages into <4 datagrams, sent {srv_dgrams_for_tick}"
    );

    // Expect: 1. NewAppearancesEvent (5 appearances), 2. MsgState (with DreamParticles),
    //         3. AddScreenObjectEvent, 4. AddClientImageEvent
    let m1 = client.recv_next(&mut server, &mut events);
    let e1 = MsgEntity::decode(&m1, schema).unwrap();
    assert_eq!(e1.source_tick, 0, "NewAppearancesEvent must use source_tick = 0");
    let mut r1 = NetSerReader::new(&e1.payload, &dict);
    assert_eq!(
        r1.read_polymorphic_type_id().unwrap(),
        Some(schema.core.new_appearances_event)
    );
    let new_apps = NewAppearancesEvent::decode_body(&mut r1).unwrap();
    assert_eq!(decompress_appearances(&new_apps.data).unwrap().len(), 5);

    let m2 = client.recv_next(&mut server, &mut events);
    let gs = MsgState::decode(&m2, schema, &dict).unwrap();
    assert_eq!(gs.state.from_sequence, 0);
    let emitter = gs
        .state
        .entity_states
        .as_ref()
        .unwrap()
        .iter()
        .find(|e| e.net_entity == 10_100)
        .expect("emitter entity in MsgState");
    assert!(emitter
        .component_changes
        .as_ref()
        .unwrap()
        .iter()
        .any(|c| matches!(
            &c.state,
            Some(ComponentState::DreamParticles(DreamParticlesComponentState { data: Some(d) })) if d.as_ref() == &particles
        )));

    let m3 = client.recv_next(&mut server, &mut events);
    let e3 = MsgEntity::decode(&m3, schema).unwrap();
    let mut r3 = NetSerReader::new(&e3.payload, &dict);
    assert_eq!(
        r3.read_polymorphic_type_id().unwrap(),
        Some(schema.core.add_screen_object_event)
    );
    assert_eq!(
        AddScreenObjectEvent::decode_body(&mut r3).unwrap().screen_object,
        15_001
    );

    let m4 = client.recv_next(&mut server, &mut events);
    let e4 = MsgEntity::decode(&m4, schema).unwrap();
    let mut r4 = NetSerReader::new(&e4.payload, &dict);
    assert_eq!(
        r4.read_polymorphic_type_id().unwrap(),
        Some(schema.core.add_client_image_event)
    );
    assert_eq!(
        AddClientImageEvent::decode_body(&mut r4).unwrap(),
        AddClientImageEvent::for_entity(10_100, 20_001)
    );

    // 5. Empty heartbeat tick fast path, then one non-empty delta tick
    assert_eq!(server.flush_all_states().unwrap(), 1);
    let hb_raw = client.recv_next(&mut server, &mut events);
    let hb = MsgState::decode(&hb_raw, schema, &dict).unwrap();
    assert_eq!(hb.state.from_sequence, gs.state.to_sequence);
    assert!(hb.state.entity_states.is_none());
    assert!(hb.state.player_states.is_none());
    assert!(hb.state.entity_deletions.is_none());

    server.scene_mut(peer_id).unwrap().upsert_atom(
        10_100,
        SceneAtom {
            name: "ParticleEmitter".into(),
            position: [3.5, 2.5],
            appearance_id: app_atom,
        },
    );
    assert_eq!(server.flush_all_states().unwrap(), 1);
    let delta_raw = client.recv_next(&mut server, &mut events);
    let delta_state = MsgState::decode(&delta_raw, schema, &dict).unwrap();
    assert_eq!(delta_state.state.from_sequence, hb.state.to_sequence);
    assert_eq!(delta_state.state.entity_states.as_ref().unwrap().len(), 1);

    // 6. Direct send_remove_client_image helper
    let rem_ev = RemoveClientImageEvent::for_entity(10_100, 20_001);
    server.send_remove_client_image(peer_id, &rem_ev).unwrap();
    let rem_raw = client.recv_next(&mut server, &mut events);
    let rem_ent = MsgEntity::decode(&rem_raw, schema).unwrap();
    assert_eq!(
        rem_ent.source_tick,
        server.current_tick().saturating_sub(1),
        "RemoveClientImageEvent must use source_tick = tick - 1"
    );
    let mut rr = NetSerReader::new(&rem_ent.payload, &dict);
    assert_eq!(
        rr.read_polymorphic_type_id().unwrap(),
        Some(schema.core.remove_client_image_event)
    );
    assert_eq!(RemoveClientImageEvent::decode_body(&mut rr).unwrap(), rem_ev);

    // 7. Verify Ss14PerfStats counters
    let stats = server.perf_stats();
    assert_eq!(stats.ticks_flushed, 3);
    assert_eq!(stats.full_states_sent, 1);
    assert_eq!(stats.delta_states_sent, 1);
    assert_eq!(stats.empty_heartbeat_ticks, 1);
    assert_eq!(stats.appearances_interned, 5);
    assert_eq!(stats.resources_sent, 2);
    assert_eq!(stats.browse_rsc_sent, 2);
    assert_eq!(stats.browse_rsc_deduped, 2);
    assert!(stats.datagrams_sent > 0);
    assert!(stats.bytes_sent > 0);

    server.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn benchmark_50_peers_500_atoms_delta_ticks() {
    const NUM_PEERS: usize = 50;
    const ATOMS_PER_PEER: usize = 500;
    const MOVING_ATOMS_PER_TICK: usize = 15;
    const REAPPEARED_ATOMS_PER_TICK: usize = 3;
    const ACTIVE_DELTA_TICKS: usize = 20;
    const IDLE_HEARTBEAT_TICKS: usize = 20;

    let dir = temp_test_dir("bench-50x500");
    let zip_path = dir.join("opendream_client.zip");
    write_synthetic_client_pack_zip(&zip_path);

    let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &zip_path);
    cfg.auth_mode = AuthMode::Disabled;
    cfg.max_peers = 128;

    let mut server = Ss14Server::start(cfg).expect("start bench Ss14Server");
    let addr = server.local_addr();
    let schema = server.schema();

    // Intern shared palette of 64 appearances (with pre-encoded TLV cache)
    let mut palette = Vec::with_capacity(64);
    for i in 0..64u32 {
        palette.push(server.intern_appearance(DreamAppearance {
            name: format!("spr_{i}"),
            icon: Some(1 + (i as i32 % 8)),
            icon_state: Some(format!("state_{i}")),
            layer: 2.0 + (i % 5) as f32 * 0.1,
            opacity: (i % 7) == 0,
            ..Default::default()
        }));
    }

    // Connect & bootstrap 50 real loopback peers
    let mut clients: Vec<(dmrun_ss14::lidgren::PeerId, SimClient)> = Vec::with_capacity(NUM_PEERS);
    let mut events = Vec::new();
    for p in 0..NUM_PEERS {
        let mut c = SimClient::connect(&mut server, addr, 50_000 + p as i64);
        c.send_reliable(
            &MsgLoginStart {
                user_name: format!("Crew_{p:02}"),
                can_auth: false,
                need_pub_key: false,
                encrypt: false,
            }
            .encode(),
        );
        let _login_ok = c.recv_next(&mut server, &mut events);
        let _dict = drive_post_login_bootstrap_to_in_game(&mut c, &mut server, schema, &mut events);
        let peer_id = events
            .drain(..)
            .find_map(|ev| match ev {
                Ss14ClientEvent::Joined { peer_id, .. } => Some(peer_id),
                _ => None,
            })
            .expect("peer Joined");
        clients.push((peer_id, c));
    }
    assert_eq!(server.in_game_peer_count(), NUM_PEERS);

    // Populate each peer with 16x16 tiles, 500 atoms, 20 screen objects, and 10 client images
    for &(peer_id, _) in &clients {
        let scene = server.scene_mut(peer_id).unwrap();
        for x in 0..16 {
            for y in 0..16 {
                scene.set_tile(x, y, Tile::from_appearance_id(palette[((x + y) as usize) % 4]));
            }
        }
        for a in 0..ATOMS_PER_PEER {
            let x = (a % 25) as f32 + 0.5;
            let y = (a / 25) as f32 + 0.5;
            scene.upsert_atom(
                10_000 + a as i32,
                SceneAtom {
                    name: format!("Atom_{a}"),
                    position: [x, y],
                    appearance_id: palette[a % 32],
                },
            );
        }
        for s in 0..20 {
            scene.upsert_screen_object(
                20_000 + s as i32,
                SceneScreenObject {
                    name: format!("Hud_{s}"),
                    appearance_id: palette[32 + (s % 16)],
                    screen_location: ScreenLocation::new(s as i32 + 1, 1, 0, 0),
                },
            );
        }
        for ci in 0..10 {
            scene.upsert_client_image(
                30_000 + ci as i32,
                SceneClientImage {
                    name: format!("Img_{ci}"),
                    appearance_id: palette[48 + (ci % 16)],
                    target: ClientImageTarget::Entity(10_000 + ci as i32),
                    particles: None,
                },
            );
        }
    }

    // Flush initial full state for all 50 peers and drain client ACKs
    let full_start = Instant::now();
    let stats_before_full = server.perf_stats();
    assert_eq!(server.flush_all_states().unwrap(), NUM_PEERS);
    let full_elapsed = full_start.elapsed();
    let stats_after_full = server.perf_stats();
    let full_dgrams = stats_after_full.datagrams_sent - stats_before_full.datagrams_sent;
    let full_bytes = stats_after_full.bytes_sent - stats_before_full.bytes_sent;

    // Drain initial packets + return ACKs to server so Lidgren reliable windows stay clear
    for _ in 0..4 {
        for (_, c) in &mut clients {
            let _ = c.drain_nonblocking();
        }
        let _ = server.poll();
        thread::sleep(Duration::from_millis(2));
    }

    // Active delta benchmark: 20 ticks × 50 peers (15 moving + 3 changing appearance per peer/tick)
    let stats_before_delta = server.perf_stats();
    let mut active_server_elapsed = Duration::ZERO;
    for tick in 0..ACTIVE_DELTA_TICKS {
        let t0 = Instant::now();
        for &(peer_id, _) in &clients {
            let scene = server.scene_mut(peer_id).unwrap();
            for m in 0..MOVING_ATOMS_PER_TICK {
                let idx = (tick * 7 + m) % ATOMS_PER_PEER;
                let x = ((idx + tick + 1) % 25) as f32 + 0.5;
                let y = (idx / 25) as f32 + 0.5;
                let app_id = if m < REAPPEARED_ATOMS_PER_TICK {
                    palette[(idx + tick + 1) % 64]
                } else {
                    palette[idx % 32]
                };
                scene.upsert_atom(
                    10_000 + idx as i32,
                    SceneAtom {
                        name: format!("Atom_{idx}"),
                        position: [x, y],
                        appearance_id: app_id,
                    },
                );
            }
        }
        assert_eq!(server.flush_all_states().unwrap(), NUM_PEERS);
        active_server_elapsed += t0.elapsed();

        // Drain UDP + ACK outside the timed server work
        for (_, c) in &mut clients {
            let _ = c.drain_nonblocking();
        }
        let _ = server.poll();
    }
    let stats_after_delta = server.perf_stats();
    let delta_dgrams = stats_after_delta.datagrams_sent - stats_before_delta.datagrams_sent;
    let delta_bytes = stats_after_delta.bytes_sent - stats_before_delta.bytes_sent;

    // Idle heartbeat benchmark: 20 ticks × 50 peers with 0 scene mutations
    let stats_before_idle = server.perf_stats();
    let mut idle_server_elapsed = Duration::ZERO;
    for _ in 0..IDLE_HEARTBEAT_TICKS {
        let t0 = Instant::now();
        assert_eq!(server.flush_all_states().unwrap(), NUM_PEERS);
        idle_server_elapsed += t0.elapsed();

        for (_, c) in &mut clients {
            let _ = c.drain_nonblocking();
        }
        let _ = server.poll();
    }
    let stats_after_idle = server.perf_stats();
    let idle_dgrams = stats_after_idle.datagrams_sent - stats_before_idle.datagrams_sent;
    let idle_bytes = stats_after_idle.bytes_sent - stats_before_idle.bytes_sent;

    let active_peer_ticks = (NUM_PEERS * ACTIVE_DELTA_TICKS) as f64;
    let idle_peer_ticks = (NUM_PEERS * IDLE_HEARTBEAT_TICKS) as f64;
    eprintln!(
        "\n=== dmrun-ss14 50-peer × 500-atom Benchmark ===\n\
         Initial Full Sync (50 peers × 500 atoms + 256 tiles + 20 HUD + 10 client.images):\n\
           total = {:.2} ms ({:.1} us/peer), datagrams = {}, bytes = {} ({:.1} B/peer)\n\
         Active Delta Ticks ({} ticks × {} peers, {} moves + {} appearance updates/peer/tick):\n\
           total = {:.2} ms ({:.2} ms/server-tick, {:.1} us/peer-tick),\n\
           datagrams = {} ({:.2}/peer-tick), bytes = {} ({:.1} B/peer-tick)\n\
         Idle Heartbeat Ticks ({} ticks × {} peers, zero mutations):\n\
           total = {:.2} ms ({:.2} ms/server-tick, {:.1} us/peer-tick),\n\
           datagrams = {} ({:.2}/peer-tick), bytes = {} ({:.1} B/peer-tick)\n\
         Final Ss14PerfStats: {:?}\n",
        full_elapsed.as_secs_f64() * 1000.0,
        full_elapsed.as_secs_f64() * 1_000_000.0 / NUM_PEERS as f64,
        full_dgrams,
        full_bytes,
        full_bytes as f64 / NUM_PEERS as f64,
        ACTIVE_DELTA_TICKS,
        NUM_PEERS,
        MOVING_ATOMS_PER_TICK,
        REAPPEARED_ATOMS_PER_TICK,
        active_server_elapsed.as_secs_f64() * 1000.0,
        active_server_elapsed.as_secs_f64() * 1000.0 / ACTIVE_DELTA_TICKS as f64,
        active_server_elapsed.as_secs_f64() * 1_000_000.0 / active_peer_ticks,
        delta_dgrams,
        delta_dgrams as f64 / active_peer_ticks,
        delta_bytes,
        delta_bytes as f64 / active_peer_ticks,
        IDLE_HEARTBEAT_TICKS,
        NUM_PEERS,
        idle_server_elapsed.as_secs_f64() * 1000.0,
        idle_server_elapsed.as_secs_f64() * 1000.0 / IDLE_HEARTBEAT_TICKS as f64,
        idle_server_elapsed.as_secs_f64() * 1_000_000.0 / idle_peer_ticks,
        idle_dgrams,
        idle_dgrams as f64 / idle_peer_ticks,
        idle_bytes,
        idle_bytes as f64 / idle_peer_ticks,
        stats_after_idle,
    );

    // Sanity assertions on counters (ticks_flushed = full + delta + empty_heartbeat)
    assert_eq!(stats_after_idle.full_states_sent, NUM_PEERS as u64);
    assert_eq!(
        stats_after_idle.delta_states_sent,
        (NUM_PEERS * ACTIVE_DELTA_TICKS) as u64
    );
    assert_eq!(
        stats_after_idle.empty_heartbeat_ticks,
        (NUM_PEERS * IDLE_HEARTBEAT_TICKS) as u64
    );
    assert_eq!(
        stats_after_idle.ticks_flushed,
        stats_after_idle.full_states_sent
            + stats_after_idle.delta_states_sent
            + stats_after_idle.empty_heartbeat_ticks
    );
    // Every idle heartbeat tick must emit exactly 1 tiny datagram per peer!
    assert_eq!(idle_dgrams, (NUM_PEERS * IDLE_HEARTBEAT_TICKS) as u64);
    // Every active delta tick (15 atoms, all appearances already sent) must fit in 1 datagram/peer!
    assert_eq!(delta_dgrams, (NUM_PEERS * ACTIVE_DELTA_TICKS) as u64);

    server.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn send_animation_delivers_new_appearances_and_nested_overlays_strictly_before_animation_event() {
    let dir = temp_test_dir("send-animation-order");
    let zip_path = dir.join("opendream_client.zip");
    write_synthetic_client_pack_zip(&zip_path);

    let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &zip_path);
    cfg.auth_mode = AuthMode::Disabled;

    let mut server = Ss14Server::start(cfg).expect("start Ss14Server");
    let addr = server.local_addr();
    let schema = server.schema();

    let mut client = SimClient::connect(&mut server, addr, 6001);
    let mut events = Vec::new();
    client.send_reliable(
        &MsgLoginStart {
            user_name: "Animator".into(),
            can_auth: false,
            need_pub_key: false,
            encrypt: false,
        }
        .encode(),
    );
    let _login_ok = client.recv_next(&mut server, &mut events);
    let dict = drive_post_login_bootstrap_to_in_game(&mut client, &mut server, schema, &mut events);
    let peer_id = events
        .drain(..)
        .find_map(|ev| match ev {
            Ss14ClientEvent::Joined { peer_id, .. } => Some(peer_id),
            _ => None,
        })
        .expect("Joined event");

    // Intern a freshly created target appearance with nested overlays (grandchild -> child -> target)
    // and an underlay AFTER the peer has already joined (so none are in MsgAllAppearances).
    let grandchild_ov = server.intern_appearance(DreamAppearance {
        name: "spark_core".into(),
        icon: Some(7),
        icon_state: Some("core".into()),
        ..Default::default()
    });
    let child_ov = server.intern_appearance(DreamAppearance {
        name: "spark_ring".into(),
        icon: Some(7),
        icon_state: Some("ring".into()),
        overlays: vec![grandchild_ov],
        ..Default::default()
    });
    let underlay_app = server.intern_appearance(DreamAppearance {
        name: "shadow".into(),
        icon: Some(7),
        icon_state: Some("shadow".into()),
        ..Default::default()
    });
    let target_app = server.intern_appearance(DreamAppearance {
        name: "anim_target".into(),
        icon: Some(7),
        icon_state: Some("glow".into()),
        overlays: vec![child_ov],
        underlays: vec![underlay_app],
        ..Default::default()
    });

    let anim = AnimationEvent {
        chain_anim: false,
        delay: 0,
        duration_ticks_100ns: 5_000_000,
        easing: 1,
        entity: 10_042,
        flags: 0,
        loop_count: 1,
        target_appearance_id: target_app,
        turf_id: None,
    };

    let dgrams_before = server.perf_stats().datagrams_sent;
    server.send_animation(peer_id, &anim).unwrap();
    let dgrams_sent = server.perf_stats().datagrams_sent - dgrams_before;
    assert_eq!(
        dgrams_sent, 1,
        "NewAppearancesEvent + AnimationEvent should coalesce into a single UDP datagram"
    );

    // 1. First message MUST be NewAppearancesEvent (source_tick = 0, topological child-before-parent)
    let (m1_method, m1_raw) = client.recv_next_with_method(&mut server, &mut events);
    assert_eq!(m1_method, NetDeliveryMethod::ReliableOrdered);
    let e1 = MsgEntity::decode(&m1_raw, schema).unwrap();
    assert_eq!(e1.source_tick, 0, "NewAppearancesEvent must use source_tick = 0");
    let mut r1 = NetSerReader::new(&e1.payload, &dict);
    assert_eq!(
        r1.read_polymorphic_type_id().unwrap(),
        Some(schema.core.new_appearances_event),
        "NewAppearancesEvent must arrive strictly before AnimationEvent"
    );
    let new_apps = NewAppearancesEvent::decode_body(&mut r1).unwrap();
    let received_ids: Vec<u32> = decompress_appearances(&new_apps.data)
        .unwrap()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(received_ids.len(), 4);
    let pos = |id: u32| received_ids.iter().position(|&x| x == id).unwrap();
    assert!(pos(grandchild_ov) < pos(child_ov));
    assert!(pos(child_ov) < pos(target_app));
    assert!(pos(underlay_app) < pos(target_app));

    // 2. Second message MUST be AnimationEvent with strictly higher entity event sequence
    let (m2_method, m2_raw) = client.recv_next_with_method(&mut server, &mut events);
    assert_eq!(m2_method, NetDeliveryMethod::ReliableOrdered);
    let e2 = MsgEntity::decode(&m2_raw, schema).unwrap();
    assert_eq!(e2.sequence, e1.sequence + 1);
    let mut r2 = NetSerReader::new(&e2.payload, &dict);
    assert_eq!(
        r2.read_polymorphic_type_id().unwrap(),
        Some(schema.core.animation_event)
    );
    assert_eq!(AnimationEvent::decode_body(&mut r2).unwrap(), anim);

    // 3. Re-sending with already-transmitted target_app MUST send ONLY AnimationEvent (no duplicate NewAppearancesEvent)
    server.send_animation(peer_id, &anim).unwrap();
    let m3_raw = client.recv_next(&mut server, &mut events);
    let e3 = MsgEntity::decode(&m3_raw, schema).unwrap();
    assert_eq!(e3.sequence, e2.sequence + 1);
    let mut r3 = NetSerReader::new(&e3.payload, &dict);
    assert_eq!(
        r3.read_polymorphic_type_id().unwrap(),
        Some(schema.core.animation_event)
    );
    assert_eq!(AnimationEvent::decode_body(&mut r3).unwrap(), anim);

    server.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn jitter_buffer_removal_ticks_handshake_timeout_verb_isolation_redial_json_and_duplicate_kick() {
    let dir = temp_test_dir("hardening-e2e");
    let zip_path = dir.join("Content.Client.zip");
    write_synthetic_client_pack_zip(&zip_path);

    // Loopback mock auth server responding twice for the same user_id (duplicate session test)
    let dup_uid = Uuid::parse_str("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee").unwrap();
    let auth_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let auth_addr = auth_listener.local_addr().unwrap();
    let auth_srv = Arc::new(TinyServer::from_listener(auth_listener, None).unwrap());
    let auth_srv_clone = Arc::clone(&auth_srv);
    let auth_handle = thread::spawn(move || {
        for _ in 0..2 {
            let Ok(req) = auth_srv_clone.recv() else {
                break;
            };
            let body = format!(
                r#"{{
                    "isValid": true,
                    "userData": {{
                        "userName": "DupCaptain",
                        "userId": "{dup_uid}",
                        "patronTier": null
                    }},
                    "connectionData": {{ "hwids": [], "trust": 1.0 }}
                }}"#
            );
            let resp = Response::from_string(body)
                .with_status_code(StatusCode(200))
                .with_header(Header::from_bytes("Content-Type", "application/json").unwrap());
            let _ = req.respond(resp);
        }
    });

    let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &zip_path);
    cfg.auth_mode = AuthMode::Optional;
    cfg.auth_server_url = format!("http://{auth_addr}/");

    let mut server = Ss14Server::start(cfg).expect("start Ss14Server");
    let addr = server.local_addr();
    let schema = server.schema();
    let expected_pub_key = server.keypair().public_key_bytes();

    // Register a dynamic admin verb AFTER startup; new joiners must NOT auto-receive it!
    let admin_verb_id = server
        .register_verb(VerbInfo::hidden_client_verb("admin-smite"))
        .unwrap();
    assert!(admin_verb_id >= 9);

    // 1. Stalled non-InGame peer (even one sending Lidgren Pings to defeat Lidgren's 15s idle
    //    timeout!) is disconnected by Ss14Server after the 20s non-InGame handshake timeout.
    let t0 = Instant::now();
    let mut stalled = SimClient::connect(&mut server, addr, 7001);
    assert_eq!(server.peer_count(), 1);
    let ping_wire = LidgrenFrame {
        msg_type: NetMessageType::Ping,
        is_fragment: false,
        seq: 0,
        payload_bit_len: 8,
        payload: vec![1],
    }
    .encode()
    .unwrap();
    for step_secs in [7u64, 14] {
        stalled.sock.send_to(&ping_wire, addr).unwrap();
        thread::sleep(Duration::from_millis(5));
        let _ = server.poll_at(t0 + Duration::from_secs(step_secs));
        assert_eq!(
            server.peer_count(),
            1,
            "peer should still be alive before 20s handshake timeout"
        );
    }
    let _ = server.poll_at(t0 + Duration::from_secs(21));
    assert_eq!(
        server.peer_count(),
        0,
        "non-InGame peer exceeding 20s handshake timeout must be disconnected"
    );
    stalled.pump_once();
    assert!(
        stalled
            .disconnected_reason
            .as_deref()
            .is_some_and(|r| r.to_ascii_lowercase().contains("timeout")
                || r.to_ascii_lowercase().contains("timed out")),
        "expected handshake timeout disconnect, got {:?}",
        stalled.disconnected_reason
    );

    // 2. X25519 unseal failure sends structured JSON with "redial": true
    let mut stale_key_client = SimClient::connect(&mut server, addr, 7002);
    let mut events = Vec::new();
    stale_key_client.send_reliable(
        &MsgLoginStart {
            user_name: "StaleKeyUser".into(),
            can_auth: true,
            need_pub_key: false,
            encrypt: true,
        }
        .encode(),
    );
    let enc_req_raw = stale_key_client.recv_next(&mut server, &mut events);
    let _enc_req = MsgEncryptionRequest::decode(&enc_req_raw).unwrap();
    // Seal with a WRONG public key (simulating server restart / key rotation)
    let wrong_pub = [0x42u8; 32];
    let bad_sealed = seal_to_public_key(&wrong_pub, &[0x11u8; 36]).unwrap();
    stale_key_client.send_reliable(
        &MsgEncryptionResponse {
            user_id: dup_uid,
            sealed_data: bad_sealed,
            legacy_hwid: Vec::new(),
        }
        .encode(),
    );
    let redial_reason = stale_key_client.expect_disconnect(&mut server);
    let redial_json: serde_json::Value =
        serde_json::from_str(&redial_reason).expect("unseal failure must send JSON reason");
    assert_eq!(redial_json["redial"], true);
    assert!(redial_json["reason"].as_str().is_some_and(|s| !s.is_empty()));

    // 3. Authenticated login #1 completes, verifies dynamic admin verb is NOT granted,
    //    and verifies RemoveScreenObjectEvent / RemoveClientImageEvent source_tick == tick - 1
    let mut c1 = SimClient::connect(&mut server, addr, 7003);
    c1.send_reliable(
        &MsgLoginStart {
            user_name: "DupCaptain".into(),
            can_auth: true,
            need_pub_key: true,
            encrypt: true,
        }
        .encode(),
    );
    let req1 = MsgEncryptionRequest::decode(&c1.recv_next(&mut server, &mut events)).unwrap();
    let secret1 = [0x51u8; 32];
    let mut pt1 = Vec::with_capacity(36);
    pt1.extend_from_slice(&secret1);
    pt1.extend_from_slice(&req1.verify_token);
    c1.send_reliable(
        &MsgEncryptionResponse {
            user_id: dup_uid,
            sealed_data: seal_to_public_key(&expected_pub_key, &pt1).unwrap(),
            legacy_hwid: Vec::new(),
        }
        .encode(),
    );
    c1.enable_encryption(&secret1);
    let _ok1 = MsgLoginSuccess::decode(&c1.recv_next(&mut server, &mut events), false).unwrap();

    // Manually check UpdateClientVerbsEvent during bootstrap to verify admin_verb_id is absent
    let _st = c1.recv_next(&mut server, &mut events);
    let _hs = c1.recv_next(&mut server, &mut events);
    let _ti = c1.recv_next(&mut server, &mut events);
    c1.send_reliable(
        &MsgMapStrClientHandshake {
            needs_strings: true,
        }
        .encode(schema)
        .unwrap(),
    );
    c1.send_reliable(&MsgTransferAckInit::encode(schema).unwrap());
    let pkg = MsgMapStrStrings::decode(&c1.recv_next(&mut server, &mut events), schema).unwrap();
    let (dict, _) = MappedStrings::from_package(&pkg.package).unwrap();
    let _tb = c1.recv_next(&mut server, &mut events);
    let _cv = c1.recv_next(&mut server, &mut events);
    c1.send_reliable(&MsgPlayerListReq::encode(schema).unwrap());
    let _pl = c1.recv_next(&mut server, &mut events);
    let _iface = c1.recv_next(&mut server, &mut events);
    c1.send_reliable(&MsgAckLoadInterface::encode(schema).unwrap());
    let _apps = c1.recv_next(&mut server, &mut events);
    let _info = c1.recv_next(&mut server, &mut events);
    let _all_v = c1.recv_next(&mut server, &mut events);
    let upd_v_raw = c1.recv_next(&mut server, &mut events);
    let upd_v_ent = MsgEntity::decode(&upd_v_raw, schema).unwrap();
    let mut ur = NetSerReader::new(&upd_v_ent.payload, &dict);
    assert_eq!(
        ur.read_polymorphic_type_id().unwrap(),
        Some(schema.core.update_client_verbs_event)
    );
    let upd_v = UpdateClientVerbsEvent::decode_body(&mut ur, schema).unwrap();
    assert!(
        !upd_v.verb_ids.contains(&admin_verb_id),
        "dynamically registered admin verb must NOT be auto-granted to new joiners"
    );

    let p1 = events
        .drain(..)
        .find_map(|ev| match ev {
            Ss14ClientEvent::Joined { peer_id, .. } => Some(peer_id),
            _ => None,
        })
        .expect("c1 Joined");

    // Add a screen object + client image on tick N, then remove both on tick N+1
    let hud_app = server.intern_appearance(DreamAppearance {
        name: "hud_item".into(),
        icon: Some(1),
        icon_state: Some("hud".into()),
        ..Default::default()
    });
    {
        let sc = server.scene_mut(p1).unwrap();
        sc.upsert_atom(
            10_500,
            SceneAtom {
                name: "Crate".into(),
                position: [2.0, 2.0],
                appearance_id: hud_app,
            },
        );
        sc.upsert_screen_object(
            16_001,
            SceneScreenObject {
                name: "HudBtn".into(),
                appearance_id: hud_app,
                screen_location: ScreenLocation::new(1, 1, 0, 0),
            },
        );
        sc.upsert_client_image(
            21_001,
            SceneClientImage {
                name: "CrateHalo".into(),
                appearance_id: hud_app,
                target: ClientImageTarget::Entity(10_500),
                particles: None,
            },
        );
    }
    assert_eq!(server.flush_all_states().unwrap(), 1);
    let m_new = MsgEntity::decode(&c1.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(m_new.source_tick, 0, "NewAppearancesEvent must use source_tick = 0");
    let _m_state1 = MsgState::decode(&c1.recv_next(&mut server, &mut events), schema, &dict).unwrap();
    let _m_add_scr = MsgEntity::decode(&c1.recv_next(&mut server, &mut events), schema).unwrap();
    let _m_add_img = MsgEntity::decode(&c1.recv_next(&mut server, &mut events), schema).unwrap();

    // Now remove both screen object and client image -> must emit with source_tick == tick - 1
    {
        let sc = server.scene_mut(p1).unwrap();
        sc.remove_screen_object(16_001);
        sc.remove_client_image(21_001);
    }
    assert_eq!(server.flush_all_states().unwrap(), 1);
    let tick_after_remove = server.current_tick();

    let m_rem_scr = MsgEntity::decode(&c1.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(
        m_rem_scr.source_tick,
        tick_after_remove - 1,
        "RemoveScreenObjectEvent must use source_tick = tick - 1"
    );
    let mut r_scr = NetSerReader::new(&m_rem_scr.payload, &dict);
    assert_eq!(
        r_scr.read_polymorphic_type_id().unwrap(),
        Some(schema.core.remove_screen_object_event)
    );
    assert_eq!(
        RemoveScreenObjectEvent::decode_body(&mut r_scr)
            .unwrap()
            .screen_object,
        16_001
    );

    let m_rem_img = MsgEntity::decode(&c1.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(
        m_rem_img.source_tick,
        tick_after_remove - 1,
        "RemoveClientImageEvent must use source_tick = tick - 1"
    );
    let mut r_img = NetSerReader::new(&m_rem_img.payload, &dict);
    assert_eq!(
        r_img.read_polymorphic_type_id().unwrap(),
        Some(schema.core.remove_client_image_event)
    );
    assert_eq!(
        RemoveClientImageEvent::decode_body(&mut r_img).unwrap(),
        RemoveClientImageEvent::for_entity(10_500, 21_001)
    );
    let m_state2 = MsgState::decode(&c1.recv_next(&mut server, &mut events), schema, &dict).unwrap();
    assert_eq!(m_state2.state.to_sequence, tick_after_remove);

    // 4. Duplicate user_id authenticated login #2 kicks c1 and emits Ss14ClientEvent::Disconnected!
    let mut c2 = SimClient::connect(&mut server, addr, 7004);
    c2.send_reliable(
        &MsgLoginStart {
            user_name: "DupCaptain".into(),
            can_auth: true,
            need_pub_key: true,
            encrypt: true,
        }
        .encode(),
    );
    let req2 = MsgEncryptionRequest::decode(&c2.recv_next(&mut server, &mut events)).unwrap();
    let secret2 = [0x62u8; 32];
    let mut pt2 = Vec::with_capacity(36);
    pt2.extend_from_slice(&secret2);
    pt2.extend_from_slice(&req2.verify_token);
    c2.send_reliable(
        &MsgEncryptionResponse {
            user_id: dup_uid,
            sealed_data: seal_to_public_key(&expected_pub_key, &pt2).unwrap(),
            legacy_hwid: Vec::new(),
        }
        .encode(),
    );
    c2.enable_encryption(&secret2);
    let _ok2 = MsgLoginSuccess::decode(&c2.recv_next(&mut server, &mut events), false).unwrap();

    // c1 must have received a Disconnect with "Logged in from another location"
    let kick_reason = c1.expect_disconnect(&mut server);
    assert!(
        kick_reason.contains("another location"),
        "expected duplicate session kick reason, got {kick_reason:?}"
    );
    // And server must have emitted Ss14ClientEvent::Disconnected for p1!
    events.extend(server.poll());
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            Ss14ClientEvent::Disconnected { peer_id, reason }
                if *peer_id == p1 && reason.contains("another location")
        )),
        "expected Ss14ClientEvent::Disconnected for kicked duplicate peer {p1:?}, events={events:?}"
    );

    server.shutdown();
    auth_handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn queued_batch_senders_mtu_pack_datagrams_and_coalesce_animation_appearances() {
    use dmrun_ss14::opendream::{
        FlickEvent, MsgBrowse, MsgSound, MsgWinClone, MsgWinSet,
    };

    let dir = temp_test_dir("queued-batch");
    let zip_path = dir.join("Content.Client.zip");
    write_synthetic_client_pack_zip(&zip_path);

    let mut cfg = Ss14ServerConfig::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, &zip_path);
    cfg.auth_mode = AuthMode::Disabled;
    let mut server = Ss14Server::start(cfg).expect("start Ss14Server");
    let addr = server.local_addr();
    let schema = server.schema();

    let mut client = SimClient::connect(&mut server, addr, 9001);
    let mut events = Vec::new();
    client.send_reliable(
        &MsgLoginStart {
            user_name: "BatchTester".into(),
            can_auth: false,
            need_pub_key: false,
            encrypt: false,
        }
        .encode(),
    );
    let _ = MsgLoginSuccess::decode(&client.recv_next(&mut server, &mut events), true).unwrap();
    let dict = drive_post_login_bootstrap_to_in_game(&mut client, &mut server, schema, &mut events);
    let peer_id = events
        .drain(..)
        .find_map(|ev| match ev {
            Ss14ClientEvent::Joined { peer_id, .. } => Some(peer_id),
            _ => None,
        })
        .expect("Joined");

    // 1. Queue 20 MsgOutputs + MsgWinSet + MsgWinClone + MsgSound + MsgBrowse and flush ONCE.
    //    All 24 messages (~600B total) MUST coalesce into at most 2 MTU-packed UDP datagrams!
    let dgrams_before = server.perf_stats().datagrams_sent;
    for i in 0..20 {
        server
            .queue_output(
                peer_id,
                &MsgOutput {
                    value: format!("chat-line-{i}"),
                    control: None,
                },
            )
            .unwrap();
    }
    server
        .queue_winset(peer_id, "mapwindow.map".into(), "focus=true".into())
        .unwrap();
    server
        .queue_winclone(peer_id, "browser".into(), "browser_1".into())
        .unwrap();
    server
        .queue_sound(peer_id, &MsgSound::stop_channel(3))
        .unwrap();
    server
        .queue_browse(
            peer_id,
            &MsgBrowse {
                size: (400, 300),
                window: Some("browser_1".into()),
                html_source: Some("<b>hi</b>".into()),
            },
        )
        .unwrap();

    // Nothing transmitted until flush_peer_now!
    assert_eq!(
        server.perf_stats().datagrams_sent,
        dgrams_before,
        "queue_* must not transmit UDP datagrams before flush_peer_now"
    );

    let (flushed_dgrams, flushed_bytes) = server.flush_peer_now(peer_id);
    assert!(flushed_bytes > 0);
    assert!(
        flushed_dgrams <= 2,
        "expected 24 small queued messages to MTU-pack into <= 2 datagrams, got {flushed_dgrams}"
    );

    // Verify all 24 messages arrive and decode in exact order
    for i in 0..20 {
        let out = MsgOutput::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
        assert_eq!(out.value, format!("chat-line-{i}"));
    }
    let ws = MsgWinSet::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(ws.control_id, "mapwindow.map");
    assert_eq!(ws.params, "focus=true");
    let wc = MsgWinClone::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(wc.control_id, "browser");
    assert_eq!(wc.clone_id, "browser_1");
    let snd = MsgSound::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(snd.sound_data.channel, 3);
    assert_eq!(snd.resource, None);
    let br = MsgBrowse::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(br.window.as_deref(), Some("browser_1"));
    assert_eq!(br.html_source.as_deref(), Some("<b>hi</b>"));

    // 2. Test queue_all_states + queue_animations (3 distinct unsent target appearances + nested overlay)
    //    + queue_flicks + flush_all_peers -> ONE coalesced NewAppearancesEvent before all 3 AnimationEvents,
    //    all packed into minimal UDP datagrams!
    let base_app = server.intern_appearance(DreamAppearance {
        name: "BaseAtom".into(),
        icon: Some(1),
        icon_state: Some("base".into()),
        ..Default::default()
    });
    let nested_ov = server.intern_appearance(DreamAppearance {
        name: "AnimOverlay".into(),
        icon: Some(1),
        icon_state: Some("ov".into()),
        ..Default::default()
    });
    let anim_app1 = server.intern_appearance(DreamAppearance {
        name: "Anim1".into(),
        icon: Some(1),
        icon_state: Some("a1".into()),
        overlays: vec![nested_ov],
        ..Default::default()
    });
    let anim_app2 = server.intern_appearance(DreamAppearance {
        name: "Anim2".into(),
        icon: Some(1),
        icon_state: Some("a2".into()),
        ..Default::default()
    });
    let anim_app3 = server.intern_appearance(DreamAppearance {
        name: "Anim3".into(),
        icon: Some(1),
        icon_state: Some("a3".into()),
        ..Default::default()
    });

    {
        let sc = server.scene_mut(peer_id).unwrap();
        sc.upsert_atom(
            10_050,
            SceneAtom {
                name: "Actor".into(),
                position: [5.0, 5.0],
                appearance_id: base_app,
            },
        );
    }

    let anims = vec![
        AnimationEvent {
            entity: 10_050,
            turf_id: None,
            target_appearance_id: anim_app1,
            duration_ticks_100ns: 2_000_000,
            easing: 1,
            loop_count: 1,
            flags: 0,
            delay: 0,
            chain_anim: false,
        },
        AnimationEvent {
            entity: 10_050,
            turf_id: None,
            target_appearance_id: anim_app2,
            duration_ticks_100ns: 2_000_000,
            easing: 1,
            loop_count: 1,
            flags: 0,
            delay: 0,
            chain_anim: true,
        },
        AnimationEvent {
            entity: 10_050,
            turf_id: None,
            target_appearance_id: anim_app3,
            duration_ticks_100ns: 2_000_000,
            easing: 1,
            loop_count: 1,
            flags: 0,
            delay: 0,
            chain_anim: true,
        },
    ];
    let flicks = vec![
        FlickEvent {
            client_ref: ClientObjectReference::entity(10_050),
            icon_id: 1,
            icon_state: Some("spark".into()),
        },
        FlickEvent {
            client_ref: ClientObjectReference::turf(5, 5, 1),
            icon_id: 1,
            icon_state: Some("flash".into()),
        },
    ];

    assert_eq!(server.queue_all_states().unwrap(), 1);
    assert_eq!(server.queue_animations(peer_id, &anims).unwrap(), 3);
    assert_eq!(server.queue_flicks(peer_id, &flicks).unwrap(), 2);
    let (tick_dgrams, _) = server.flush_all_peers();
    assert!(
        tick_dgrams <= 2,
        "expected full state + coalesced animations + flicks to pack into <= 2 datagrams, got {tick_dgrams}"
    );

    // Expected exact wire sequence:
    //   1. NewAppearancesEvent (base_app) [source_tick = 0]
    //   2. MsgState (spawns entity 10_050)
    //   3. ONE coalesced NewAppearancesEvent (nested_ov before anim_app1, plus anim_app2, anim_app3) [source_tick = 0]
    //   4..6. AnimationEvent 1..3
    //   7..8. FlickEvent 1..2
    let m1 = MsgEntity::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(m1.source_tick, 0);
    let mut r1 = NetSerReader::new(&m1.payload, &dict);
    assert_eq!(
        r1.read_polymorphic_type_id().unwrap(),
        Some(schema.core.new_appearances_event)
    );
    let apps1 = decompress_appearances(&NewAppearancesEvent::decode_body(&mut r1).unwrap().data)
        .unwrap();
    assert_eq!(apps1.len(), 1);
    assert_eq!(apps1[0].0, base_app);

    let m2 = MsgState::decode(&client.recv_next(&mut server, &mut events), schema, &dict).unwrap();
    assert!(m2
        .state
        .entity_states
        .as_ref()
        .unwrap()
        .iter()
        .any(|e| e.net_entity == 10_050));

    let m3 = MsgEntity::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
    assert_eq!(m3.source_tick, 0);
    let mut r3 = NetSerReader::new(&m3.payload, &dict);
    assert_eq!(
        r3.read_polymorphic_type_id().unwrap(),
        Some(schema.core.new_appearances_event)
    );
    let anim_app_ids: Vec<u32> =
        decompress_appearances(&NewAppearancesEvent::decode_body(&mut r3).unwrap().data)
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
    assert_eq!(
        anim_app_ids.len(),
        4,
        "all 3 animation targets + nested overlay must coalesce into ONE NewAppearancesEvent: {anim_app_ids:?}"
    );
    let pos_ov = anim_app_ids.iter().position(|&id| id == nested_ov).unwrap();
    let pos_a1 = anim_app_ids.iter().position(|&id| id == anim_app1).unwrap();
    assert!(
        pos_ov < pos_a1,
        "nested overlay must precede parent animation appearance"
    );

    for expected_target in [anim_app1, anim_app2, anim_app3] {
        let ma = MsgEntity::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
        let mut ra = NetSerReader::new(&ma.payload, &dict);
        assert_eq!(
            ra.read_polymorphic_type_id().unwrap(),
            Some(schema.core.animation_event)
        );
        let decoded = AnimationEvent::decode_body(&mut ra).unwrap();
        assert_eq!(decoded.entity, 10_050);
        assert_eq!(decoded.target_appearance_id, expected_target);
    }

    for expected_state in ["spark", "flash"] {
        let mf = MsgEntity::decode(&client.recv_next(&mut server, &mut events), schema).unwrap();
        let mut rf = NetSerReader::new(&mf.payload, &dict);
        assert_eq!(
            rf.read_polymorphic_type_id().unwrap(),
            Some(schema.core.flick_event)
        );
        let decoded = FlickEvent::decode_body(&mut rf, schema).unwrap();
        assert_eq!(decoded.icon_state.as_deref(), Some(expected_state));
    }

    server.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
