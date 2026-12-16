//! Public replay publication is atomic at round end. No file-system path from
//! the request may select a private track, temporary or deterministic recording.
use super::{auth_response, http_asset::header};
use dmrun_protocol::replay_archive::{ReplayArchiveReader, FLAG_HAS_ADMIN_TRACK};
use serde_json::json;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use tiny_http::{Method, Request, Response};

fn open(dir: &Path, id: &str) -> Option<ReplayArchiveReader<File>> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    let path = dir.join(format!("{id}.dmrec"));
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let (file, _) = super::open_regular(&path).ok()??;
    let r = ReplayArchiveReader::new(file).ok()?;
    if r.flags & FLAG_HAS_ADMIN_TRACK != 0 || r.header["ended_unix_ms"].as_u64()? == 0 {
        return None;
    }
    Some(r)
}
fn range(value: &str, size: u64) -> Option<(u64, u64)> {
    if size == 0 {
        return None;
    }
    let (a, b) = value.trim().strip_prefix("bytes=")?.split_once('-')?;
    if a.is_empty() {
        let n = b.parse::<u64>().ok()?;
        return (n > 0).then_some((size.saturating_sub(n), size - 1));
    }
    let start = a.parse::<u64>().ok()?;
    let end = if b.is_empty() {
        size - 1
    } else {
        b.parse::<u64>().ok()?.min(size - 1)
    };
    (start <= end).then_some((start, end))
}
pub(super) fn serve_file_with_reader(req: Request, reader: ReplayArchiveReader<File>) {
    let size = reader.size;
    let mut file = reader.into_inner();
    let mut headers = vec![
        header("Accept-Ranges", "bytes"),
        header("Content-Type", "application/octet-stream"),
        header("X-Content-Type-Options", "nosniff"),
    ];
    let (status, start, len) = if let Some(h) = req.headers().iter().find(|h| h.field.equiv("Range")) {
        let Some((a, b)) = range(h.value.as_str(), size) else {
            let _ = req.respond(Response::empty(416).with_header(header("Content-Range", &format!("bytes */{size}"))));
            return;
        };
        headers.push(header("Content-Range", &format!("bytes {a}-{b}/{size}")));
        (206, a, b + 1 - a)
    } else {
        (200, 0, size)
    };
    if file.seek(SeekFrom::Start(start)).is_err() {
        return auth_response(req, 500, json!({}));
    }
    let _ = req.respond(Response::new(
        status.into(),
        headers,
        file.take(len),
        len.try_into().ok(),
        None,
    ));
}

pub(super) fn open_admin_archive(id: &str) -> Option<ReplayArchiveReader<File>> {
    if !crate::replay_visual::valid_archive_id(id) {
        return None;
    }
    let cfg = crate::replay_visual::current_config()?;
    let path = if id.ends_with(".recovered") {
        cfg.dir.join(".recovered").join(format!("{id}.dmrec"))
    } else {
        cfg.dir.join(format!("{id}.dmrec"))
    };
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let (file, _) = super::open_regular(&path).ok()??;
    ReplayArchiveReader::new(file).ok()
}

pub(super) fn serve(req: Request) {
    let Some(cfg) = crate::replay_visual::current_config().filter(|c| c.publish_after_round_end) else {
        return auth_response(req, 404, json!({}));
    };
    if req.method() != &Method::Get {
        return auth_response(req, 405, json!({}));
    }
    let path = req.url().split('?').next().unwrap_or("");
    if path == "/api/replays" {
        let mut list = vec![];
        for e in std::fs::read_dir(&cfg.dir).into_iter().flatten().flatten() {
            // Never descend into .pending or .recovered, even for public-track data.
            if !e.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let name = e.file_name();
            let Some(id) = name.to_str().and_then(|s| s.strip_suffix(".dmrec")) else {
                continue;
            };
            if let Some(r) = open(&cfg.dir, id) {
                list.push(json!({"id":id,"header":r.header,"byte_len":r.size,"duration_ms":r.index["duration_ms"]}));
            }
        }
        list.sort_by_key(|v| std::cmp::Reverse(v["header"]["started_unix_ms"].as_u64()));
        return auth_response(req, 200, json!(list));
    }
    let Some((id, action)) = path.strip_prefix("/api/replays/").and_then(|s| s.split_once('/')) else {
        return auth_response(req, 404, json!({}));
    };
    let Some(reader) = open(&cfg.dir, id) else {
        return auth_response(req, 404, json!({}));
    };
    if action == "index" {
        return auth_response(
            req,
            200,
            json!({"header":reader.header,"index":reader.index,"flags":reader.flags}),
        );
    }
    if action != "file" {
        return auth_response(req, 404, json!({}));
    }
    serve_file_with_reader(req, reader);
}
#[test]
fn suffix_and_unsatisfiable_ranges() {
    assert_eq!(range("bytes=-12", 20), Some((8, 19)));
    assert_eq!(range("bytes=8-", 20), Some((8, 19)));
    assert_eq!(range("bytes=20-21", 20), None);
    assert_eq!(range("bytes=1-3,5-7", 20), None);
}
