//! DreamSeeker's client.preload_rsc HTTP package and its content-ID lookup.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::net::{IpAddr, ToSocketAddrs};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{ensure, Context, Result};
use tempfile::{NamedTempFile, TempDir};
use url::Url;

use super::resources::{
    decode_record_bytes, is_preloaded_kind, sound_extension, validate_dmi, word, IconKey,
    FLAGGED_ID_STATE, ICON, MAX_BROWSER_MEDIA, MAX_ICON, MAX_SOUND, PNG, SOUND,
};
use crate::byond_resources::{resource_kind_for_path, update_content_id};

const MAX_PACKAGE: u64 = 1 << 30;
const MAX_MEMBERS: usize = 262_144;

/// The URL follows the fixed 22-byte prefix in the 516 config frame. It is
/// populated both at startup and when the game assigns preload_rsc later.
pub(super) fn advertised_url(body: &[u8]) -> Option<Url> {
    let tail = body.get(22..)?;
    let end = tail.iter().position(|&byte| byte == 0)?;
    parse_url(std::str::from_utf8(&tail[..end]).ok()?).ok()
}

pub(crate) fn parse_url(text: &str) -> Result<Url> {
    ensure!(
        text.len() <= 4096 && !text.chars().any(char::is_control),
        "invalid HTTP preload URL"
    );
    let mut url = Url::parse(text).context("invalid HTTP preload URL")?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none(),
        "HTTP preload requires an HTTP(S) URL without userinfo"
    );
    url.set_fragment(None);
    Ok(url)
}

#[derive(Default)]
pub(super) struct Packages {
    // DreamSeeker retains a package by URL. Keep the last successful ZIP/RSC
    // for simultaneous tabs and reconnects, without retaining obsolete URLs.
    recent: Mutex<Option<(Url, NamedTempFile, u64)>>,
}

impl Packages {
    pub(super) fn get(
        &self,
        url: &Url,
        upstream: IpAddr,
        explicit: bool,
        closing: &AtomicBool,
    ) -> Result<(File, u64, bool)> {
        let mut recent = self.recent.lock().unwrap();
        ensure!(!closing.load(Ordering::Acquire), "bridge session closed");
        if let Some((cached_url, file, size)) = recent.as_ref() {
            if cached_url == url {
                return Ok((file.reopen()?, *size, true));
            }
        }
        let (file, size) = download(url, upstream, explicit, closing)?;
        let reader = file.reopen()?;
        *recent = Some((url.clone(), file, size));
        Ok((reader, size, false))
    }
}

fn public_address(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_unspecified()
                && !ip.is_multicast()
                && !ip.is_broadcast()
                && !matches!(
                    ip.octets(),
                    [0, ..] | [100, 64..=127, ..] | [192, 0, 0, _] | [240..=255, ..]
                )
        }
        IpAddr::V6(ip) => ip.segments()[0] & 0xe000 == 0x2000,
    }
}

fn download(
    url: &Url,
    upstream: IpAddr,
    explicit: bool,
    closing: &AtomicBool,
) -> Result<(NamedTempFile, u64)> {
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(15))
        .timeout(Duration::from_secs(900))
        .resolver(move |address: &str| {
            let allowed: Vec<_> = address
                .to_socket_addrs()?
                .filter(|addr| {
                    explicit
                        || addr.ip().to_canonical() == upstream.to_canonical()
                        || public_address(addr.ip())
                })
                .collect();
            if allowed.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "HTTP preload hostname resolves outside the permitted network",
                ));
            }
            Ok(allowed)
        })
        .build();
    let mut url = url.clone();
    for _ in 0..5 {
        ensure!(!closing.load(Ordering::Acquire), "bridge session closed");
        let reply = match agent
            .get(url.as_str())
            .set("Accept-Encoding", "identity")
            .call()
        {
            Ok(reply) => reply,
            Err(ureq::Error::Status(code, _)) => {
                anyhow::bail!("HTTP preload returned status {code}")
            }
            Err(ureq::Error::Transport(error)) => {
                anyhow::bail!("HTTP preload transport failed ({:?})", error.kind())
            }
        };
        if matches!(reply.status(), 301 | 302 | 303 | 307 | 308) {
            let location = reply
                .header("Location")
                .context("HTTP preload redirect has no location")?;
            url = parse_url(url.join(location)?.as_str())?;
            continue;
        }
        ensure!(
            reply.status() == 200,
            "unexpected HTTP preload status {}",
            reply.status()
        );
        let len = reply
            .header("Content-Length")
            .and_then(|len| len.parse::<u64>().ok());
        ensure!(
            len.is_none_or(|len| len <= MAX_PACKAGE),
            "HTTP preload package exceeds size limit"
        );
        if super::trace_enabled() {
            eprintln!(
                "[bridge-trace] HTTP preload response: status={}, content_length={len:?}",
                reply.status()
            );
        }
        let mut file = NamedTempFile::new()?;
        let mut reader = reply.into_reader();
        let mut size = 0;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            ensure!(!closing.load(Ordering::Acquire), "bridge session closed");
            let n = reader.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            ensure!(
                size <= MAX_PACKAGE,
                "HTTP preload package exceeds size limit"
            );
            file.write_all(&buffer[..n])?;
        }
        ensure!(
            size != 0 && len.is_none_or(|len| size == len),
            "incomplete HTTP preload package"
        );
        return Ok((file, size));
    }
    anyhow::bail!("too many HTTP preload redirects")
}

pub(super) struct Imported {
    pub dir: TempDir,
    pub paths: HashMap<IconKey, String>,
}

impl Imported {
    pub(super) fn read(
        mut file: File,
        size: u64,
        root: &Path,
        wanted: &HashSet<IconKey>,
        closing: &AtomicBool,
    ) -> Result<Self> {
        let mut import = Self {
            dir: tempfile::Builder::new()
                .prefix("http-preload-")
                .tempdir_in(root)?,
            paths: HashMap::new(),
        };
        let mut magic = [0; 4];
        file.rewind()?;
        file.read_exact(&mut magic)?;
        file.rewind()?;
        let mut scratch = Vec::new();
        if magic.starts_with(b"PK") {
            let mut zip = zip::ZipArchive::new(file)?;
            ensure!(
                zip.len() <= MAX_MEMBERS,
                "too many files in HTTP preload package"
            );
            let mut expanded = 0u64;
            for index in 0..zip.len() {
                ensure!(!closing.load(Ordering::Acquire), "bridge session closed");
                let entry = zip.by_index(index)?;
                let len = entry.size();
                expanded = expanded
                    .checked_add(len)
                    .filter(|&n| n <= MAX_PACKAGE)
                    .context("expanded HTTP preload exceeds size limit")?;
                if !entry.is_file() || len == 0 {
                    continue;
                }
                let name = entry.name().to_owned();
                if Path::new(&name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rsc"))
                {
                    import.read_rsc(
                        &mut BufReader::new(entry),
                        len,
                        wanted,
                        &mut scratch,
                        closing,
                    )?;
                } else if let Some(kind) = kind_from_name(&name) {
                    if len > max_size(kind) as u64 {
                        continue;
                    }
                    scratch.clear();
                    entry.take(len + 1).read_to_end(&mut scratch)?;
                    ensure!(
                        scratch.len() as u64 == len,
                        "invalid HTTP preload member length"
                    );
                    let key = (kind, update_content_id(u32::MAX, &scratch));
                    if wanted.contains(&key) {
                        import.add(key, name.as_bytes(), &scratch)?;
                    }
                }
            }
        } else {
            import.read_rsc(
                &mut BufReader::new(file),
                size,
                wanted,
                &mut scratch,
                closing,
            )?;
        }
        Ok(import)
    }

    fn read_rsc(
        &mut self,
        stream: &mut impl BufRead,
        mut remaining: u64,
        wanted: &HashSet<IconKey>,
        bytes: &mut Vec<u8>,
        closing: &AtomicBool,
    ) -> Result<()> {
        while remaining != 0 {
            ensure!(!closing.load(Ordering::Acquire), "bridge session closed");
            ensure!(remaining >= 5, "truncated HTTP RSC header");
            let mut prefix = [0; 5];
            stream.read_exact(&mut prefix)?;
            let size = u64::from(word(&prefix, 0)?) + 5;
            ensure!(size <= remaining, "invalid HTTP RSC record size");
            remaining -= size;
            let mut record = (&mut *stream).take(size - 5);
            if prefix[4] == 1 {
                let mut header = [0; 17];
                record.read_exact(&mut header)?;
                let kind = header[0] & 0x7f;
                let flagged = header[0] & 0x80 != 0;
                if flagged {
                    let mut state = FLAGGED_ID_STATE;
                    decode_record_bytes(&mut header[1..5], &mut state);
                }
                let id = word(&header, 1)?;
                let key = (kind, id);
                let len = word(&header, 13)? as usize;
                if is_preloaded_kind(kind)
                    && wanted.contains(&key)
                    && !self.paths.contains_key(&key)
                    && (1..=max_size(kind)).contains(&len)
                {
                    let mut name = Vec::new();
                    (&mut record).take(4097).read_until(0, &mut name)?;
                    ensure!(
                        name.pop() == Some(0) && record.limit() >= len as u64,
                        "invalid HTTP RSC name"
                    );
                    bytes.resize(len, 0);
                    record.read_exact(bytes)?;
                    if flagged {
                        let mut state = id;
                        decode_record_bytes(bytes, &mut state);
                    }
                    if update_content_id(u32::MAX, bytes) == id {
                        self.add(key, &name, bytes)?;
                    }
                }
            } else {
                ensure!(prefix[4] == 0, "invalid HTTP RSC record status");
            }
            let skip = record.limit();
            ensure!(
                io::copy(&mut record, &mut io::sink())? == skip,
                "truncated HTTP RSC record"
            );
        }
        ensure!(
            stream.fill_buf()?.is_empty(),
            "invalid expanded HTTP RSC length"
        );
        Ok(())
    }

    fn add(&mut self, key @ (kind, id): IconKey, name: &[u8], bytes: &[u8]) -> Result<()> {
        if self.paths.contains_key(&key) || (kind == ICON && validate_dmi(bytes).is_err()) {
            return Ok(());
        }
        let filename = match kind {
            ICON => format!("{id:08x}.dmi"),
            SOUND => format!("{id:08x}.{}", sound_extension(name)),
            _ => format!("{kind:02x}-{id:08x}.bin"),
        };
        fs::write(self.dir.path().join(&filename), bytes)?;
        self.paths.insert(key, filename);
        Ok(())
    }
}

fn max_size(kind: u8) -> usize {
    match kind {
        ICON => MAX_ICON,
        SOUND => MAX_SOUND,
        _ => MAX_BROWSER_MEDIA,
    }
}

fn kind_from_name(name: &str) -> Option<u8> {
    resource_kind_for_path(name).or_else(|| {
        match Path::new(name)
            .extension()?
            .to_str()?
            .to_ascii_lowercase()
            .as_str()
        {
            "png" => Some(PNG),
            "jpg" | "jpeg" => Some(11),
            "gif" => Some(13),
            "ttf" | "otf" => Some(14),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_url_only_from_the_preload_field() {
        let mut config = hex_config_prefix();
        config.extend_from_slice(b"https://cdn.example/assets.zip?v=2\0Commands\0");
        assert_eq!(
            advertised_url(&config).unwrap().as_str(),
            "https://cdn.example/assets.zip?v=2"
        );
        config.insert(22, 0);
        assert!(advertised_url(&config).is_none());
        assert!(parse_url("http://user:password@cdn.example/").is_err());
        assert!(parse_url("file:///tmp/archive.zip").is_err());
    }

    fn hex_config_prefix() -> Vec<u8> {
        b"\0\0\x01\x01\0\x01\x01\0\x01\0\0\0\0\xab\0\0\x04\x02\xea\x01\0\0".to_vec()
    }

    #[test]
    fn imports_only_announced_ids_from_rsc_and_loose_zip_members() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let dmi = include_bytes!("../../../tests/native/garments.dmi");
        let icon_id = update_content_id(u32::MAX, dmi);
        let sound = include_bytes!("../../../tests/native/protocol-probe/beep.wav");
        let sound_id = update_content_id(u32::MAX, sound);

        let name = b"../../floor.dmi\0";
        let mut record = Vec::new();
        record.extend(((17 + name.len() + dmi.len()) as u32).to_le_bytes());
        record.extend([1, ICON]);
        record.extend(icon_id.to_le_bytes());
        record.extend([0; 8]);
        record.extend((dmi.len() as u32).to_le_bytes());
        record.extend(name);
        record.extend(dmi);

        let mut zip = zip::ZipWriter::new(tempfile::tempfile()?);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("game.rsc", options)?;
        zip.write_all(&record)?;
        zip.start_file("../../../beep.wav", options)?;
        zip.write_all(sound)?;
        zip.start_file("unannounced.wav", options)?;
        zip.write_all(b"extra contents")?;
        let file = zip.finish()?;
        let missing = (ICON, 0x12345678);
        let wanted = HashSet::from([(ICON, icon_id), (SOUND, sound_id), missing]);
        let imported = Imported::read(
            file.try_clone()?,
            file.metadata()?.len(),
            dir.path(),
            &wanted,
            &AtomicBool::default(),
        )?;
        assert_eq!(imported.paths.len(), 2);
        assert!(!imported.paths.contains_key(&missing));
        assert_eq!(
            fs::read(imported.dir.path().join(&imported.paths[&(ICON, icon_id)]))?,
            dmi
        );
        assert_eq!(
            fs::read(
                imported
                    .dir
                    .path()
                    .join(&imported.paths[&(SOUND, sound_id)])
            )?,
            sound
        );
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}
