use std::path::{Component, Path, PathBuf};

pub fn safe_join(root: &Path, rel: &str, allow_root_links: bool) -> Option<PathBuf> {
    if rel.split(['/', '\\']).any(|seg| seg == "..") {
        return None;
    }
    let rel = Path::new(rel);
    let mut parts = rel.components();
    let Component::Normal(first) = parts.find(|part| *part != Component::CurDir)? else {
        return None;
    };
    let canon = root.join(rel).canonicalize().ok()?;
    if allow_root_links {
        // Game installations can link top-level resource directories into
        // another checkout. Never follow a nested escape from that target.
        let link = root.join(first);
        if link.symlink_metadata().ok()?.file_type().is_symlink() {
            return canon.starts_with(link.canonicalize().ok()?).then_some(canon);
        }
    }
    canon.starts_with(root.canonicalize().ok()?).then_some(canon)
}

fn is_md5_hex(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn generated_icon(name: &str) -> bool {
    if let Some(hash) = name
        .strip_prefix("icon-")
        .and_then(|s| s.strip_suffix(".dmi").or_else(|| s.strip_suffix(".png")))
    {
        return is_md5_hex(hash);
    }
    name.strip_suffix(".dmi")
        .and_then(|s| s.split_once("-delay-"))
        .is_some_and(|(digest, delays)| is_md5_hex(digest) && is_md5_hex(delays))
}

pub fn generated_sound(name: &str) -> bool {
    if name.contains(['/', '\\']) {
        return false;
    }
    let Some(rest) = name.strip_prefix("snd-") else {
        return false;
    };
    let Some((hash, base)) = rest.split_once('-') else {
        return false;
    };
    hash.len() == 32
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && !base.is_empty()
        && !matches!(base, "." | "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_icon_matches_md5_names_only() {
        assert!(generated_icon("icon-0123456789abcdef0123456789abcdef.dmi"));
        assert!(generated_icon("icon-0123456789abcdef0123456789abcdef.png"));
        assert!(generated_icon(
            "0123456789abcdef0123456789abcdef-delay-fedcba9876543210fedcba9876543210.dmi"
        ));
        assert!(!generated_icon(
            "0123456789abcdef0123456789abcdef-delay-short.dmi"
        ));
        assert!(!generated_icon(
            "short-delay-0123456789abcdef0123456789abcdef.dmi"
        ));
        assert!(!generated_icon(
            "0123456789abcdef0123456789abcdef-delay-fedcba9876543210fedcba9876543210.png"
        ));
        assert!(!generated_icon("icon-short.dmi"));
        assert!(!generated_icon("custom.dmi"));
    }

    #[test]
    fn generated_sound_matches_md5_prefixed_names_only() {
        assert!(generated_sound("snd-0123456789abcdef0123456789abcdef-invalid.ogg"));
        assert!(generated_sound("snd-0123456789ABCDEF0123456789ABCDEF-preview.wav"));
        assert!(!generated_sound("snd-short-invalid.ogg"));
        assert!(!generated_sound("snd-0123456789abcdef0123456789abcdef-"));
        assert!(!generated_sound("snd-0123456789abcdef0123456789abcdef-.."));
        assert!(!generated_sound("snd-0123456789abcdef0123456789abcdef-a/b.ogg"));
        assert!(!generated_sound("invalid.ogg"));
    }

    #[test]
    fn safe_join_rejects_parent_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("ok.txt");
        std::fs::write(&inside, "hi").unwrap();
        assert!(safe_join(dir.path(), "ok.txt", false).is_some());
        assert!(safe_join(dir.path(), "../ok.txt", false).is_none());
    }
}
