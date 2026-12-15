use super::{archive::*, player::Player, recorder::Recorder};
use crate::protocol::{
    DmrbFrameSpec, FlickMsg, SessionEvent, SoundCue, ViewAppearances, encode_dmrb_frame,
};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
};

fn header() -> ReplayArchiveHeader {
    ReplayArchiveHeader {
        round_id: json!(1),
        world_name: "Test".into(),
        map_name: "Station".into(),
        max_x: 32,
        max_y: 32,
        max_z: 2,
        icon_size: 32,
        tick_lag: 0.5,
        record_hz: 20.,
        started_unix_ms: 10,
        ended_unix_ms: Some(160),
        asset_base_url: None,
        asset_hash: None,
    }
}
fn world() -> Vec<u8> {
    encode(&header(),FULL_WORLD|HAS_ADMIN_TRACK,[
        json!({"keyframe":true,"world_time_start":1.0,"ticks":[{"tick":0,"wt":1.0,
            "chunks":[{"z":1,"cx":0,"cy":0,"rows":[[1,16,16,0,"floor",{}],[2,1,1,0,"outside",{}]]},{"z":1,"cx":1,"cy":0,"rows":[[3,17,16,1,"door",{}]]}],
            "chat":[{"text":"hello"},{"text":"private","vis":"admin"},{"text":"hidden","admin":true}]}]}),
        json!({"keyframe":false,"world_time_start":1.5,"ticks":[{"tick":1,"wt":1.5,"chunks":[{"z":1,"cx":0,"cy":0,"rows":[]},{"z":2,"cx":1,"cy":1,"rows":[[4,24,24,2,"mob",{}]]}],"mobs":[{"id":4,"name":"Ada","x":24,"y":24,"z":2}]}]}),
        json!({"keyframe":true,"world_time_start":2.0,"ticks":[{"tick":2,"wt":2.0,"chunks":[]}]}),
    ]).unwrap()
}
fn with_file(bytes: &[u8], run: impl FnOnce(&str)) {
    let p = std::env::temp_dir().join(format!(
        "dmrun-replay-{}-{}.dmrec",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut f = std::fs::File::create_new(&p).unwrap();
    f.write_all(bytes).unwrap();
    drop(f);
    run(p.to_str().unwrap());
    std::fs::remove_file(p).unwrap();
}
fn view(e: &[SessionEvent]) -> &crate::protocol::DecodedView {
    e.iter()
        .find_map(|ev| {
            if let SessionEvent::View(v) = ev {
                Some(v.as_ref())
            } else {
                None
            }
        })
        .unwrap()
}
#[test]
fn archive_integrity_and_seek_slicer() {
    let mut bytes = world();
    assert_eq!(&bytes[..8], b"DMRREC1\0");
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        assert_eq!(p.archive.keyframe(1), 0);
        assert_eq!(p.archive.keyframe(2), 2);
        let first = p.seek(0).unwrap();
        assert_eq!(first.len(), 3);
        assert_eq!(view(&first).atoms.len(), 2);
        assert_eq!(view(&p.advance(0.05).unwrap()).atoms.len(), 1);
        let follow = p.control(&json!({"action":"follow","id":4})).unwrap();
        assert_eq!(view(&follow).cz, Some(2));
        assert_eq!(view(&follow).atoms[0].id, 4);
        assert!(view(&p.seek(2).unwrap()).atoms.is_empty());
        p.control(&json!({"action":"step","delta":-1})).unwrap();
        assert_eq!(p.tick, 1);
        assert!(!p.playing);
        p.control(&json!({"action":"speed","speed":0.25})).unwrap();
        p.control(&json!({"action":"play"})).unwrap();
        assert!(p.advance(0.15).unwrap().is_empty());
        assert!(!p.advance(0.05).unwrap().is_empty());
    });
    bytes[40] ^= 1;
    with_file(&bytes, |path| assert!(Archive::open(path).is_err()));
}
#[test]
fn http_fetches_only_metadata_and_target_keyframe() {
    let bytes = world();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let path = format!(
        "http://{}/api/replays/test/file",
        server.local_addr().unwrap()
    );
    let task = std::thread::spawn(move || {
        let mut spans = vec![];
        for _ in 0..5 {
            let (mut stream, _) = server.accept().unwrap();
            let headers = BufReader::new(&stream)
                .lines()
                .map(|v| v.unwrap())
                .take_while(|s| !s.is_empty())
                .collect::<Vec<_>>();
            let range = headers
                .iter()
                .find(|v| v.to_ascii_lowercase().starts_with("range:"))
                .unwrap()
                .split_once('=')
                .unwrap()
                .1;
            let (l, r) = range.split_once('-').unwrap();
            let (a, b) = if l.is_empty() {
                (bytes.len() - r.parse::<usize>().unwrap(), bytes.len() - 1)
            } else {
                (l.parse().unwrap(), r.parse().unwrap())
            };
            spans.push((a, b));
            write!(stream,"HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {a}-{b}/{}\r\nConnection: close\r\n\r\n",b+1-a,bytes.len()).unwrap();
            stream.write_all(&bytes[a..=b]).unwrap();
        }
        spans
    });
    let mut p = Player::open(&path).unwrap();
    p.seek(2).unwrap();
    let spans = task.join().unwrap();
    assert_eq!(spans[0].1 - spans[0].0 + 1, 52);
    assert_eq!(
        spans.last().unwrap().0 as u64,
        p.archive.index.segments[2].offset
    );
}
#[test]
fn pov_clip_ring_eviction_and_media_roundtrip() {
    let mut rec = Recorder::default();
    let mut apps = ViewAppearances::new();
    for ms in [0, 180001] {
        let v=apps.decode_view_json(&json!({"t":"view","wt":2.5,"cx":5,"cy":6,"atoms":[[9,5,6,2,"Test",{"i":"a.dmi","density":1}]],"screen":[],"eyeStepFrac":[3,9],"sightSolidOpaque":"010"})).unwrap();
        rec.push(ms, &SessionEvent::View(Box::new(v))).unwrap();
    }
    rec.push(180010, &SessionEvent::Sound(SoundCue::default()))
        .unwrap();
    rec.push(
        180012,
        &SessionEvent::Flick(FlickMsg {
            id: 9,
            kind: "state".into(),
            value: "wave".into(),
            icon: None,
        }),
    )
    .unwrap();
    rec.push(
        180015,
        &SessionEvent::ChatOutput {
            control: None,
            text: "hi".into(),
        },
    )
    .unwrap();
    with_file(&rec.encode(180020, None).unwrap(), |path| {
        let mut p = Player::open(path).unwrap();
        assert_eq!(p.archive.flags, POV_SINGLE_VIEW);
        assert_eq!(p.last(), 0);
        let e = p.seek(0).unwrap();
        assert_eq!(view(&e).atoms[0].app.density, Some(true));
        assert_eq!(view(&e).eye_step, Some([3. / 16., 9. / 16.]));
        assert_eq!(view(&e).eye_step_frac, view(&e).eye_step);
        assert_eq!(view(&e).sight_solid_opaque.as_deref(), Some("010"));
        assert!(e.iter().any(|e| matches!(e, SessionEvent::Flick(_))));
        assert!(
            e.iter()
                .any(|e| matches!(e,SessionEvent::ChatOutput{text,..} if text=="hi"))
        );
        assert!(e.iter().any(|e| matches!(e, SessionEvent::Sound(_))));
    });
    assert!(rec.encode(400000, None).is_err());
}
#[test]
fn binary_only_pov() {
    let raw = encode_dmrb_frame(
        &DmrbFrameSpec {
            cx: 18,
            ..Default::default()
        },
        true,
    )
    .unwrap();
    let mut rec = Recorder::default();
    rec.push(100, &SessionEvent::PovKeyframe(raw.clone().into()))
        .unwrap();
    with_file(&rec.encode(200, None).unwrap(), |path| {
        let mut p = Player::open(path).unwrap();
        assert_eq!(view(&p.advance(0.).unwrap()).cx, 18);
    });
    let tick = json!({"tick":7,"wt":3.,"pov_dmrb_b64":crate::webview_ipc::encode_base64(&raw)});
    let bytes = encode(
        &header(),
        POV_SINGLE_VIEW,
        [json!({"keyframe":true,"ticks":[tick]})],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        assert_eq!(view(&p.seek(7).unwrap()).cx, 18);
    });
}
