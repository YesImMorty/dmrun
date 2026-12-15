//! Stock BYOND `.rsc` resource archive inspection, content-CRC verification,
//! and safe extraction.
//!
//! Matches the binary record layout verified in `server/src/byond_resources.rs`:
//! - `[0..4]`  `u32 LE` record_size (`next_offset = offset + record_size + 5`)
//! - `[4]`     `u8`     active flag (`1` = active record, `0` = deleted/padding)
//! - `[5]`     `u8`     resource kind (`1` = file/other, `2` = sound, `3` = icon/DMI)
//! - `[6..10]` `u32 LE` DreamMaker content CRC-32 (non-reflected poly `0xaf`, init `0xffffffff`)
//! - `[10..14]``u32 LE` reserved / timestamp low
//! - `[14..18]``u32 LE` modified timestamp
//! - `[18..22]``u32 LE` payload length in bytes
//! - `[22..]`  NUL-terminated C string path, immediately followed by `payload_len` bytes

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use crate::output::{extraction_path, validate_path, PendingFile, IO_SIZE};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};

pub const RESOURCE_FILE: u8 = 1;
pub const RESOURCE_SOUND: u8 = 2;
pub const RESOURCE_ICON: u8 = 3;

const MAX_RECORD_NAME_LEN: u64 = 4096;
const MAX_PAYLOAD_LEN: usize = 64 * 1024 * 1024;

// Non-reflected BYOND content CRC-32 lookup table, polynomial 0xaf.
static CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut x = (i as u32) << 24;
        let mut j = 0;
        while j < 8 {
            x = (x << 1) ^ if x >> 31 != 0 { 0xaf } else { 0 };
            j += 1;
        }
        table[i] = x;
        i += 1;
    }
    table
};

/// Compute DreamMaker's content ID CRC-32 (`init = u32::MAX`, poly `0xaf`, no final XOR).
pub fn byond_content_crc(bytes: &[u8]) -> u32 {
    update_crc(u32::MAX, bytes)
}

pub(crate) fn update_crc(mut crc: u32, bytes: &[u8]) -> u32 {
    for &b in bytes {
        crc = (crc << 8) ^ CRC_TABLE[((crc >> 24) as u8 ^ b) as usize];
    }
    crc
}

pub fn kind_name(rtype: u8) -> &'static str {
    match rtype {
        RESOURCE_FILE => "file",
        RESOURCE_SOUND => "sound",
        RESOURCE_ICON => "icon",
        _ => "other",
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RscEntry {
    pub index: usize,
    pub active: bool,
    pub rtype: u8,
    pub kind: String,
    pub name: String,
    pub size: u32,
    pub record_offset: u64,
    pub payload_offset: u64,
    pub stored_crc32: String,
    pub computed_crc32: String,
    pub crc_valid: bool,
    pub sha256: String,
    pub modified: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct RscSummary {
    pub path: String,
    pub file_size: u64,
    pub total_records: usize,
    pub active_records: usize,
    pub deleted_records: usize,
    pub valid_crc_records: usize,
    pub total_payload_bytes: u64,
    pub entries: Vec<RscEntry>,
}

/// Inspect all records in a stock BYOND `.rsc` archive without modifying it.
pub fn inspect_rsc(path: &Path) -> Result<RscSummary> {
    parse_rsc_impl(path, None)
}

/// Inspect and safely extract all active records from a stock BYOND `.rsc` archive into `out_dir`.
pub fn extract_rsc(path: &Path, out_dir: &Path) -> Result<RscSummary> {
    fs::create_dir_all(out_dir).with_context(|| {
        format!(
            "failed to create extraction directory {}",
            out_dir.display()
        )
    })?;
    parse_rsc_impl(path, Some(out_dir))
}

fn parse_rsc_impl(path: &Path, extract_to: Option<&Path>) -> Result<RscSummary> {
    let file = File::open(path)
        .with_context(|| format!("failed to open RSC archive {}", path.display()))?;
    let file_size = file.metadata()?.len();
    let mut stream = BufReader::with_capacity(IO_SIZE, file);
    let mut raw_name = Vec::new();
    let mut names = std::collections::HashSet::new();

    let mut offset = 0u64;
    let mut entries = Vec::new();
    let mut active_records = 0usize;
    let mut deleted_records = 0usize;
    let mut valid_crc_records = 0usize;
    let mut total_payload_bytes = 0u64;

    while offset < file_size {
        ensure!(
            file_size - offset >= 22,
            "truncated RSC record header at offset {offset}"
        );
        let mut header = [0u8; 22];
        stream.read_exact(&mut header)?;
        let word = |i: usize| u32::from_le_bytes(header[i..i + 4].try_into().unwrap());
        let record_span = u64::from(word(0));
        let next = offset
            .checked_add(record_span)
            .and_then(|v| v.checked_add(5))
            .ok_or_else(|| anyhow::anyhow!("RSC record offset overflow at {offset}"))?;
        ensure!(
            next <= file_size && next >= offset + 22,
            "invalid RSC record size at offset {offset}: next={next}, file_size={file_size}"
        );

        ensure!(header[4] <= 1, "invalid RSC active flag at offset {offset}");
        let active = header[4] == 1;
        let rtype = header[5];
        let stored_crc = word(6);
        let modified = word(14);
        let payload_len = word(18) as usize;

        if !active {
            deleted_records += 1;
            stream.seek_relative((record_span - 17) as i64)?;
            offset = next;
            continue;
        }

        ensure!(
            payload_len <= MAX_PAYLOAD_LEN,
            "RSC payload exceeds safety limit ({payload_len} bytes) at offset {offset}"
        );
        let available_for_name = (next - offset - 22)
            .checked_sub(payload_len as u64)
            .ok_or_else(|| anyhow::anyhow!("invalid RSC payload length at offset {offset}"))?;

        raw_name.clear();
        (&mut stream)
            .take(available_for_name.min(MAX_RECORD_NAME_LEN))
            .read_until(0, &mut raw_name)?;
        let name_bytes = raw_name
            .strip_suffix(&[0])
            .ok_or_else(|| anyhow::anyhow!("unterminated RSC entry name at offset {offset}"))?;
        let name = String::from_utf8_lossy(name_bytes).replace('\\', "/");
        let payload_offset = offset + 22 + raw_name.len() as u64;

        let mut output = if let Some(dir) = extract_to {
            std::str::from_utf8(name_bytes).context("invalid UTF-8 RSC extraction path")?;
            ensure!(
                names.insert(name.to_lowercase()),
                "duplicate RSC path: {name}"
            );
            let dest = extraction_path(dir, &name)?;
            let (pending, file) = PendingFile::create(&dest)?;
            Some((dest, pending, file))
        } else {
            None
        };

        // Borrow payload slices directly, including when a record spans buffers.
        let mut digest = Sha256::new();
        let mut computed_crc = u32::MAX;
        let mut remaining = payload_len;
        while remaining > 0 {
            let buf = stream.fill_buf()?;
            ensure!(!buf.is_empty(), "truncated RSC payload at offset {offset}");
            let n = remaining.min(buf.len());
            let chunk = &buf[..n];
            digest.update(chunk);
            computed_crc = update_crc(computed_crc, chunk);
            if let Some((_, _, file)) = &mut output {
                file.write_all(chunk)?;
            }
            stream.consume(n);
            remaining -= n;
        }
        let crc_valid = computed_crc == stored_crc;
        if let Some((dest, pending, file)) = output {
            ensure!(crc_valid, "RSC CRC mismatch for {name}");
            drop(file);
            pending.publish(&dest)?;
        }
        valid_crc_records += usize::from(crc_valid);
        let sha256 = hex_lower(&digest.finalize());

        let index = entries.len();
        entries.push(RscEntry {
            index,
            active: true,
            rtype,
            kind: kind_name(rtype).to_owned(),
            name,
            size: payload_len as u32,
            record_offset: offset,
            payload_offset,
            stored_crc32: format!("{stored_crc:08x}"),
            computed_crc32: format!("{computed_crc:08x}"),
            crc_valid,
            sha256,
            modified,
        });
        active_records += 1;
        total_payload_bytes += payload_len as u64;

        let padding = next - payload_offset - payload_len as u64;
        if padding > 0 {
            stream.seek_relative(padding as i64)?;
        }
        offset = next;
    }

    Ok(RscSummary {
        path: path.display().to_string(),
        file_size,
        total_records: active_records + deleted_records,
        active_records,
        deleted_records,
        valid_crc_records,
        total_payload_bytes,
        entries,
    })
}

/// Ensure an archive path is strictly relative and cannot traverse outside its root.
pub fn sanitize_relative_path(raw: &str) -> Result<PathBuf> {
    validate_path(raw)?;
    Ok(PathBuf::from(raw))
}

pub fn hex_lower(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod common;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_crc_matches_stock_hello_icons() {
        let expected = [
            ("floors.dmi", 0x639a797e_u32),
            ("pets.dmi", 0x2744b2d7_u32),
            ("toy.dmi", 0x58e8e372_u32),
            ("walls.dmi", 0x045d028a_u32),
        ];
        for (name, id) in expected {
            let bytes = common::stock_icon(name);
            assert_eq!(byond_content_crc(&bytes), id, "CRC mismatch for {name}");
        }
    }
}
