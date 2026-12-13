//! Read-only rust_g Git metadata calls, using the same repository and revision semantics.
use chrono::{format::Item, DateTime, Utc};
use std::path::Path;

fn utc_date(seconds: i64, format: &str) -> Option<String> {
    let time = DateTime::<Utc>::from_timestamp(seconds, 0)?;
    let fields = chrono::format::StrftimeItems::new(format);
    if fields.clone().any(|item| item == Item::Error) {
        return None;
    }
    Some(time.format_with_items(fields).to_string())
}

pub fn read(root: &Path, rev: &str, date_format: Option<&str>) -> String {
    let repo = match gix::open(root) {
        Ok(repo) => repo,
        Err(error) => return format!("failed to open repository: {error}"),
    };
    let Ok(id) = repo.rev_parse_single(rev) else {
        return String::new();
    };
    let Some(format) = date_format else {
        return id.to_string();
    };
    let time = id
        .object()
        .ok()
        .and_then(|object| object.try_into_commit().ok())
        .and_then(|commit| {
            commit
                .committer()
                .ok()?
                .time()
                .ok()
                .map(|time| time.seconds)
        });
    time.and_then(|seconds| utc_date(seconds, format))
        .unwrap_or_default()
}

pub fn head_date(root: &Path, format: &str) -> String {
    // rust_g 7.0 reads the last physical reflog field, including an empty
    // trailing line. Its HEAD helper also works in deployments with only logs.
    let Ok(log) = std::fs::read_to_string(root.join(".git/logs/HEAD")) else {
        return String::new();
    };
    let seconds = log
        .rsplit('\n')
        .next()
        .and_then(|line| line.split_ascii_whitespace().nth(4))
        .and_then(|stamp| stamp.parse().ok());
    seconds
        .and_then(|stamp| utc_date(stamp, format))
        .unwrap_or_default()
}
