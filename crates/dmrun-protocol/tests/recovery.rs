use dmrun_protocol::replay_archive::*;
use serde_json::json;
use std::{fs, io::Cursor};

fn fixture() -> (Vec<u8>, Vec<usize>) {
    let mut w = ReplayArchiveWriter::new(
        Cursor::new(vec![]),
        FLAG_FULL_WORLD | FLAG_HAS_ADMIN_TRACK,
        json!({"started_unix_ms":500,"ended_unix_ms":0,"round_id":"private"}),
    )
    .unwrap();
    let mut offsets = vec![w.output().get_ref().len()];
    for i in 0..3 {
        w.write_segment(&json!({"keyframe":i==0,"ticks":[
            {"tick":i*10,"wt":100+i*10,"mobs":[{"id":1,"name":i}],"markers":[{"vis":"admin","kind":"join"}]},
            {"tick":i*10+5,"wt":105+i*10}
        ]}))
        .unwrap();
        offsets.push(w.output().get_ref().len());
    }
    (w.finish(4000).unwrap().into_inner(), offsets)
}

#[test]
fn truncation_recovers_only_whole_segments_and_preserves_privacy() {
    let (data, pos) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.partial");
    for cut in [
        0,
        5,
        19,
        pos[0] - 1,
        pos[0] + 10,
        pos[1] - 1,
        pos[1],
        pos[2] + 12,
        pos[2] + 30,
        pos[3] - 1,
        pos[3],
        data.len() - 1,
        data.len(),
    ] {
        let dest = dir.path().join(format!("{cut}.dmrec"));
        fs::write(&src, &data[..cut]).unwrap();
        let result = recover_archive(&src, &dest);
        assert_eq!(fs::read(&src).unwrap(), data[..cut]);
        if cut < pos[1] {
            assert!(result.is_err() && !dest.exists());
            continue;
        }
        let report = result.unwrap();
        let n = pos.iter().rposition(|&p| p <= cut).unwrap();
        assert_eq!(report.recovered_segments, n as u32);
        assert_eq!(report.incomplete, cut < data.len());
        assert_eq!(
            report.discarded_tail_bytes,
            if cut == data.len() { 0 } else { (cut - pos[n]) as u64 }
        );
        assert_eq!(report.total_ticks, n as u32 * 10 - 5);
        assert_eq!(
            report.duration_ms,
            if cut == data.len() {
                3500
            } else {
                report.total_ticks as u64 * 100
            }
        );
        let mut reader = ReplayArchiveReader::new(fs::File::open(&dest).unwrap()).unwrap();
        reader.verify().unwrap();
        assert_ne!(reader.flags & FLAG_HAS_ADMIN_TRACK, 0);
        assert_eq!(reader.index["markers"].as_array().unwrap().len(), n);
        assert_eq!(reader.index["mobs"][0]["name"], n - 1);
        for i in 0..n {
            assert_eq!(reader.read_segment(i as u32).unwrap()["ticks"][0]["tick"], i * 10);
        }
        assert!(recover_archive(&src, &dest).is_err());
    }
}

#[test]
fn corrupt_prefix_payload_and_header_do_not_resync_at_later_deltas() {
    let (data, pos) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("b.partial");
    for (i, offset) in [
        0,
        8,
        12,
        16,
        pos[0] + 4,
        pos[1],
        pos[1] + 4,
        pos[1] + 8,
        pos[1] + 12,
        pos[1] + 16,
        pos[1] + 20,
        pos[1] + 24,
    ]
    .into_iter()
    .enumerate()
    {
        let mut bytes = data.clone();
        bytes[offset..offset + 4].fill(255);
        fs::write(&src, &bytes).unwrap();
        let dest = dir.path().join(i.to_string());
        let result = recover_archive(&src, &dest);
        if offset < pos[1] {
            assert!(result.is_err() && !dest.exists());
        } else {
            assert_eq!(result.unwrap().recovered_segments, 1);
            ReplayArchiveReader::new(fs::File::open(dest).unwrap())
                .unwrap()
                .verify()
                .unwrap();
        }
    }
}

#[test]
fn raw_codec_requires_keyframe_and_checks_interior_order() {
    let (mut data, pos) = fixture();
    data.truncate(pos[0]);
    let dir = tempfile::tempdir().unwrap();
    for (key, mid) in [(false, 5), (true, 12), (true, 5)] {
        let mut bytes = data.clone();
        let body = serde_json::to_vec(
            &json!({"keyframe":key,"ticks":[{"tick":0,"wt":0},{"tick":mid,"wt":5},{"tick":10,"wt":10}]}),
        )
        .unwrap();
        let n = body.len() as u32;
        for v in [0, 0, 0, 10, n, n] {
            bytes.extend(v.to_le_bytes());
        }
        bytes.extend(body);
        let src = dir.path().join("raw.partial");
        fs::write(&src, bytes).unwrap();
        let dest = dir.path().join("raw.dmrec");
        assert_eq!(recover_archive(&src, &dest).is_ok(), key && mid == 5);
    }
}
