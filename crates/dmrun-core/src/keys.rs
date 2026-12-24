/// A key as a player may choose it: letters, digits and spaces, at most 24 characters.
pub fn clean_key(key: &str) -> String {
    key.chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .take(24)
        .collect::<String>()
        .trim()
        .to_string()
}

/// BYOND's ckey(): the key's letters, digits and `@` (tg's fake keys), lowercased.
/// BYOND also drops non-ASCII letters; dmrun keeps them so that Chinese
/// player names have a ckey.
pub fn ckey(key: &str) -> String {
    if key.is_ascii() {
        let mut out = String::with_capacity(key.len());
        for b in key.bytes() {
            if b.is_ascii_alphanumeric() || b == b'@' {
                out.push(b.to_ascii_lowercase() as char);
            }
        }
        return out;
    }
    key.chars()
        .filter(|c| c.is_alphanumeric() || *c == '@')
        .collect::<String>()
        .to_lowercase()
}

/// Case-preserving BYOND key spelling used by ckeyEx() and game admin displays.
pub fn ckey_ex(key: &str) -> String {
    key.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '-' | '_'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_normalization_matches_dmrun_rules() {
        assert_eq!(ckey("Alice_123!"), "alice123");
        assert_eq!(ckey("@FakeKey"), "@fakekey");
        assert_eq!(ckey("李雷"), "李雷");
        assert_eq!(ckey_ex("Alice_1-2@"), "Alice_1-2@");
        assert_eq!(clean_key("  Alice!! 42  "), "Alice 42");
    }
}
