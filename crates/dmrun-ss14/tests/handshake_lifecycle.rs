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
use dmrun_ss14::lidgren::packet::{decode_datagram, LidgrenFrame, NetMessageType};
use dmrun_ss14::lidgren::{
    encode_connect_frame, encode_connection_established_frame, encode_disconnect_frame,
    DEFAULT_APP_ID,
};
use dmrun_ss14::netser::{MappedStrings, NetSerReader};
use dmrun_ss14::opendream::{
    decompress_appearances, AllVerbsEvent, AtomClickedEvent, ClickParams, ClientObjectReference,
    DreamAppearance, DreamMobSightComponentState, ExecuteVerbEvent, MsgAckLoadInterface,
    MsgAllAppearances, MsgBrowseResource, MsgBrowseResourceRequest, MsgBrowseResourceResponse,
    MsgLoadInterface, MsgLookupResource, MsgLookupResourceResponse, MsgOutput, MsgPromptResponse,
    MsgRequestResource, MsgResource, MsgSelectStatPanel, MsgTopic, MsgUpdateClientInfo,
    NewAppearancesEvent, PromptValue, SceneAtom, ScreenLocation, UpdateClientVerbsEvent,
};
use dmrun_ss14::robust::{
    ComponentState, CvarValue, EyeComponentState, LoginType, MsgConVars, MsgEncryptionRequest,
    MsgEncryptionResponse, MsgEntity, MsgLoginStart, MsgLoginSuccess, MsgMapStrClientHandshake,
    MsgMapStrServerHandshake, MsgMapStrStrings, MsgPlayerList, MsgPlayerListReq, MsgState,
    MsgStateAck, MsgStateRequestFull, MsgStringTableEntries, MsgSyncTimeBase, MsgTransferAckInit,
    MsgTransferInit, Tile,
};
use dmrun_ss14::schema::ProtocolSchema;
use dmrun_ss14::server::{Ss14ClientEvent, Ss14Server, Ss14ServerConfig};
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
    incoming_data: VecDeque<Vec<u8>>,
    disconnected_reason: Option<String>,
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
        thread::sleep(Duration::from_millis(5));
        let _ = server.poll();

        Self {
            sock,
            server_addr,
            next_seq: 0,
            encryption: None,
            reassembler: FragmentReassembler::default(),
            incoming_data: VecDeque::new(),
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

    fn pump_once(&mut self) {
        let mut buf = [0u8; 65_536];
        let mut acks: Vec<(u8, u16)> = Vec::new();
        while let Ok((len, _)) = self.sock.recv_from(&mut buf) {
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
                        self.incoming_data.push_back(plain);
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

    fn recv_next(&mut self, server: &mut Ss14Server, server_events: &mut Vec<Ss14ClientEvent>) -> Vec<u8> {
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
    assert_eq!(login_ok.user_name, "GuestAssistant");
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
                assert_eq!(username, "GuestAssistant");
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

    // Client receives NewAppearancesEvent strictly BEFORE MsgState!
    let new_app_raw = client.recv_next(&mut server, &mut events);
    let new_app_ent = MsgEntity::decode(&new_app_raw, schema).unwrap();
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
    let bdata =
        MsgBrowseResourceResponse::decode(&client.recv_next(&mut server, &mut events), schema)
            .unwrap();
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
