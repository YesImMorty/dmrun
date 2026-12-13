//! BYOND key normalization, `.dmf` macro lookup precedence, and `[[*]]` command substitution.
//!
//! Shared across Native (`egui`/`winit`) and Web (`KeyboardEvent`) input stacks so key
//! resolution order (`Alt+Ctrl+Shift+Key -> Key -> Any`, with `+UP` release suffix) and
//! multi-line macro expansion behave identically everywhere.

use std::collections::HashMap;

/// Map physical DOM `KeyboardEvent.code` punctuation & numpad operator codes to BYOND key names.
/// Prioritized whenever `code` is present so IME-translated punctuation (e.g. Chinese `；` with
/// `code = "Semicolon"`, or Windows IME `key = "Process"`) resolves cleanly to the physical key.
fn physical_punctuation_or_numpad_code(code: &str) -> Option<&'static str> {
    match code {
        "Backquote" => Some("`"),
        "Minus" => Some("-"),
        "Equal" => Some("="),
        "BracketLeft" => Some("["),
        "BracketRight" => Some("]"),
        "Backslash" => Some("\\"),
        "Semicolon" => Some(";"),
        "Quote" => Some("'"),
        "Comma" => Some(","),
        "Period" => Some("."),
        "Slash" => Some("/"),
        "NumpadAdd" => Some("Add"),
        "NumpadSubtract" => Some("Subtract"),
        "NumpadMultiply" => Some("Multiply"),
        "NumpadDivide" => Some("Divide"),
        "NumpadDecimal" => Some("Decimal"),
        "NumpadEnter" => Some("Return"),
        _ => None,
    }
}

/// Map physical DOM `KeyboardEvent.code` named/navigation/modifier/function keys as fallback
/// when `key` is IME-masked (e.g. `"Process"` or `"Unidentified"`).
fn physical_named_code(code: &str) -> Option<String> {
    let named = match code {
        "ArrowUp" => Some("North"),
        "ArrowDown" => Some("South"),
        "ArrowLeft" => Some("West"),
        "ArrowRight" => Some("East"),
        "Enter" => Some("Return"),
        "Backspace" => Some("Back"),
        "Escape" => Some("Escape"),
        "Tab" => Some("Tab"),
        "Space" => Some("Space"),
        "Delete" => Some("Delete"),
        "Insert" => Some("Insert"),
        "Home" => Some("Northwest"),
        "End" => Some("Southwest"),
        "PageUp" => Some("Northeast"),
        "PageDown" => Some("Southeast"),
        "ControlLeft" | "ControlRight" => Some("Ctrl"),
        "ShiftLeft" | "ShiftRight" => Some("Shift"),
        "AltLeft" | "AltRight" => Some("Alt"),
        _ => None,
    };
    if let Some(n) = named {
        return Some(n.to_string());
    }
    if let Some(digits) = code.strip_prefix('F') {
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            return Some(format!("F{digits}"));
        }
    }
    None
}

/// Normalize a browser `KeyboardEvent` `(key, code)` or canonical key label into a BYOND
/// `.dmf` macro key name (direct port of `client/src/input.ts::byondKeyName`).
pub fn normalize_byond_key_name(key: &str, code: Option<&str>) -> String {
    let trimmed_code = code.map(str::trim).filter(|c| !c.is_empty());

    // Prioritize physical `code` for punctuation & numpad operators so Chinese IME punctuation
    // (e.g. `；` with `code = "Semicolon"`) and Windows IME `Process` keys always map reliably.
    if let Some(c) = trimmed_code {
        if let Some(mapped) = physical_punctuation_or_numpad_code(c) {
            return mapped.to_string();
        }
    }

    let trimmed = if key == " " { " " } else { key.trim() };
    let named = match trimmed {
        "ArrowUp" | "Up" | "North" => Some("North"),
        "ArrowDown" | "Down" | "South" => Some("South"),
        "ArrowLeft" | "Left" | "West" => Some("West"),
        "ArrowRight" | "Right" | "East" => Some("East"),
        "Enter" | "Return" => Some("Return"),
        "Backspace" | "Back" => Some("Back"),
        "Escape" | "Esc" => Some("Escape"),
        "Tab" => Some("Tab"),
        " " | "Space" | "Spacebar" => Some("Space"),
        "Delete" | "Del" => Some("Delete"),
        "Insert" | "Ins" => Some("Insert"),
        "Home" | "Northwest" => Some("Northwest"),
        "End" | "Southwest" => Some("Southwest"),
        "PageUp" | "Northeast" => Some("Northeast"),
        "PageDown" | "Southeast" => Some("Southeast"),
        "Control" | "Ctrl" => Some("Ctrl"),
        "Shift" => Some("Shift"),
        "Alt" => Some("Alt"),
        _ => None,
    };
    if let Some(n) = named {
        return n.to_string();
    }

    // Function keys F1..F24.
    if let Some(digits) = trimmed
        .strip_prefix('F')
        .or_else(|| trimmed.strip_prefix('f'))
    {
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            return format!("F{digits}");
        }
    }

    // Physical DOM `KeyboardEvent.code` fallbacks (`KeyW`, `Digit1`, `Numpad4`, or IME-masked named keys).
    if let Some(c) = trimmed_code {
        if let Some(letter) = c.strip_prefix("Key") {
            if letter.len() == 1 && letter.as_bytes()[0].is_ascii_uppercase() {
                return letter.to_string();
            }
        }
        if let Some(digit) = c.strip_prefix("Digit") {
            if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() {
                return digit.to_string();
            }
        }
        if let Some(num) = c.strip_prefix("Numpad") {
            if num.len() == 1 && num.as_bytes()[0].is_ascii_digit() {
                return format!("Numpad{num}");
            }
        }
        if let Some(named_from_code) = physical_named_code(c) {
            return named_from_code;
        }
    }

    if trimmed.chars().count() == 1 {
        trimmed.to_ascii_uppercase()
    } else {
        trimmed.to_string()
    }
}

/// Map a canonical BYOND directional/WASD key name to a BYOND cardinal direction bitflag
/// (`NORTH = 1`, `SOUTH = 2`, `EAST = 4`, `WEST = 8`).
pub fn byond_key_to_move_dir(byond_key: &str) -> Option<u8> {
    match byond_key.trim().to_ascii_uppercase().as_str() {
        "W" | "NORTH" => Some(1),
        "S" | "SOUTH" => Some(2),
        "D" | "EAST" => Some(4),
        "A" | "WEST" => Some(8),
        _ => None,
    }
}

/// Build the ordered list of uppercase `.dmf` macro lookup keys for a key event:
/// `"ALT+CTRL+SHIFT+<KEY>[+UP]"` -> `"<KEY>[+UP]"` -> `"ANY[+UP]"`.
pub fn macro_lookup_candidates(
    byond_key: &str,
    alt: bool,
    ctrl: bool,
    shift: bool,
    up: bool,
    allow_any: bool,
) -> Vec<String> {
    let mut mods = String::new();
    if alt && !byond_key.eq_ignore_ascii_case("Alt") {
        mods.push_str("Alt+");
    }
    if ctrl && !byond_key.eq_ignore_ascii_case("Ctrl") {
        mods.push_str("Ctrl+");
    }
    if shift && !byond_key.eq_ignore_ascii_case("Shift") {
        mods.push_str("Shift+");
    }
    let suffix = if up { "+UP" } else { "" };
    let mut candidates = Vec::with_capacity(3);
    if !mods.is_empty() {
        candidates.push(format!("{mods}{byond_key}{suffix}").to_ascii_uppercase());
    }
    candidates.push(format!("{byond_key}{suffix}").to_ascii_uppercase());
    if allow_any {
        candidates.push(format!("ANY{suffix}"));
    }
    candidates
}

/// Look up the most specific active macro command in an uppercase-keyed macro map:
/// `"Alt+Ctrl+Shift+<Key>"` -> `"<Key>"` -> `"Any"` (with `"+UP"` suffix on release).
pub fn lookup_macro_command<'a>(
    macros: &'a HashMap<String, String>,
    byond_key: &str,
    alt: bool,
    ctrl: bool,
    shift: bool,
    up: bool,
    allow_any: bool,
) -> Option<&'a str> {
    if macros.is_empty() {
        return None;
    }
    for name in macro_lookup_candidates(byond_key, alt, ctrl, shift, up, allow_any) {
        if let Some(cmd) = macros.get(&name) {
            return Some(cmd.as_str());
        }
    }
    None
}

/// Split a `.dmf` / `winset` macro command into non-empty executable lines,
/// unescaping outer quotes and `\n` / `\r\n` / `\r` / `\t` sequences.
pub fn split_macro_command_lines(command: &str) -> Vec<String> {
    let trimmed = command.trim();
    let unescaped = if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        unescape_skin_text(&trimmed[1..trimmed.len() - 1])
    } else {
        trimmed
            .replace("\\r\\n", "\n")
            .replace("\\n", "\n")
            .replace("\\r", "\n")
    };
    unescaped
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// Substitute `[[*]]` in a single macro line with the triggered BYOND key name.
pub fn substitute_macro_key(line: &str, key: &str) -> String {
    line.replace("[[*]]", key)
}

/// Split a macro command into executable lines and perform BYOND placeholder substitution
/// (`[[*]]`, plus optional `[[map.mouse-pos]]` and `[[map.size]]`).
pub fn substitute_macro_command(
    command: &str,
    key: &str,
    mouse_pos: Option<[i32; 2]>,
    map_size: Option<[i32; 2]>,
) -> Vec<String> {
    let mouse_str = mouse_pos.map(|[x, y]| format!("{x} {y}"));
    let size_str = map_size.map(|[w, h]| format!("{w} {h}"));
    split_macro_command_lines(command)
        .into_iter()
        .map(|raw_line| {
            let mut line = substitute_macro_key(&raw_line, key);
            if let Some(ref mp) = mouse_str {
                line = line.replace("[[map.mouse-pos]]", mp);
            }
            if let Some(ref ms) = size_str {
                line = line.replace("[[map.size]]", ms);
            }
            line
        })
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn unescape_skin_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                match n {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            } else {
                out.push('\\');
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_dom_and_byond_key_names() {
        assert_eq!(normalize_byond_key_name("ArrowUp", None), "North");
        assert_eq!(normalize_byond_key_name("Enter", None), "Return");
        assert_eq!(normalize_byond_key_name(" ", Some("Space")), "Space");
        assert_eq!(normalize_byond_key_name("Control", None), "Ctrl");
        assert_eq!(normalize_byond_key_name("f12", None), "F12");
        assert_eq!(normalize_byond_key_name("w", Some("KeyW")), "W");
        assert_eq!(normalize_byond_key_name("!", Some("Digit1")), "1");
        assert_eq!(normalize_byond_key_name("4", Some("Numpad4")), "Numpad4");
        assert_eq!(byond_key_to_move_dir("W"), Some(1));
        assert_eq!(byond_key_to_move_dir("South"), Some(2));
        assert_eq!(byond_key_to_move_dir("D"), Some(4));
        assert_eq!(byond_key_to_move_dir("West"), Some(8));
        assert_eq!(byond_key_to_move_dir("Q"), None);
    }

    #[test]
    fn normalizes_physical_punctuation_numpad_and_chinese_ime_keys() {
        // Physical punctuation codes take priority even when Chinese IME emits full-width glyphs or Process.
        let punctuation_cases = [
            ("·", "Backquote", "`"),
            ("—", "Minus", "-"),
            ("＝", "Equal", "="),
            ("【", "BracketLeft", "["),
            ("】", "BracketRight", "]"),
            ("、", "Backslash", "\\"),
            ("；", "Semicolon", ";"),
            ("：", "Semicolon", ";"),
            ("‘", "Quote", "'"),
            ("，", "Comma", ","),
            ("。", "Period", "."),
            ("？", "Slash", "/"),
            ("Process", "Semicolon", ";"),
            ("Process", "BracketLeft", "["),
        ];
        for (key, code, expected) in punctuation_cases {
            assert_eq!(
                normalize_byond_key_name(key, Some(code)),
                expected,
                "key='{key}' code='{code}' should normalize to '{expected}'"
            );
        }

        // Physical numpad operators & NumpadEnter.
        let numpad_cases = [
            ("+", "NumpadAdd", "Add"),
            ("-", "NumpadSubtract", "Subtract"),
            ("*", "NumpadMultiply", "Multiply"),
            ("/", "NumpadDivide", "Divide"),
            (".", "NumpadDecimal", "Decimal"),
            ("Delete", "NumpadDecimal", "Decimal"),
            ("Enter", "NumpadEnter", "Return"),
            ("Process", "NumpadEnter", "Return"),
        ];
        for (key, code, expected) in numpad_cases {
            assert_eq!(
                normalize_byond_key_name(key, Some(code)),
                expected,
                "key='{key}' code='{code}' should normalize to '{expected}'"
            );
        }

        // Windows Chinese IME masked `key = "Process"` resolves physical letters, digits, named & F-keys.
        assert_eq!(normalize_byond_key_name("Process", Some("KeyW")), "W");
        assert_eq!(normalize_byond_key_name("Process", Some("Digit1")), "1");
        assert_eq!(normalize_byond_key_name("Process", Some("Space")), "Space");
        assert_eq!(normalize_byond_key_name("Process", Some("ArrowUp")), "North");
        assert_eq!(normalize_byond_key_name("Process", Some("Tab")), "Tab");
        assert_eq!(normalize_byond_key_name("Process", Some("Enter")), "Return");
        assert_eq!(normalize_byond_key_name("Process", Some("Escape")), "Escape");
        assert_eq!(normalize_byond_key_name("Process", Some("F5")), "F5");
        assert_eq!(normalize_byond_key_name("Process", Some("ControlLeft")), "Ctrl");
    }

    #[test]
    fn lookup_follows_exact_precedence_and_up_suffix() {
        let mut macros = HashMap::new();
        macros.insert("ALT+CTRL+SHIFT+W".to_string(), "combo".to_string());
        macros.insert("W".to_string(), "walk_north".to_string());
        macros.insert("ANY".to_string(), "KeyDown \"[[*]]\"".to_string());
        macros.insert("ANY+UP".to_string(), "KeyUp \"[[*]]\"".to_string());

        // Most specific modifier combo wins over plain W and Any.
        assert_eq!(
            lookup_macro_command(&macros, "W", true, true, true, false, true),
            Some("combo")
        );
        // Unmatched modifier combo falls back to plain W.
        assert_eq!(
            lookup_macro_command(&macros, "W", false, true, false, false, true),
            Some("walk_north")
        );
        // Unbound key falls back to Any when allow_any == true.
        assert_eq!(
            lookup_macro_command(&macros, "D", false, false, false, false, true),
            Some("KeyDown \"[[*]]\"")
        );
        assert_eq!(
            lookup_macro_command(&macros, "D", false, false, false, false, false),
            None
        );
        // Key release appends +UP and hits ANY+UP.
        assert_eq!(
            lookup_macro_command(&macros, "D", false, false, false, true, true),
            Some("KeyUp \"[[*]]\"")
        );
        // Modifier key itself does not duplicate its own prefix (Alt+Alt -> Alt).
        assert_eq!(
            macro_lookup_candidates("Alt", true, false, false, false, false),
            vec!["ALT".to_string()]
        );
    }

    #[test]
    fn splits_and_substitutes_macro_commands() {
        let lines = substitute_macro_command(
            "\"KeyDown \\\"[[*]]\\\"\\n.output log [[map.mouse-pos]] [[map.size]]\"",
            "D",
            Some([120, 240]),
            Some([480, 480]),
        );
        assert_eq!(
            lines,
            vec![
                "KeyDown \"D\"".to_string(),
                ".output log 120 240 480 480".to_string()
            ]
        );
    }
}
