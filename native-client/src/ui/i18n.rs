//! Multi-language UI localization (`zh-Hans`, `zh-Hant`, `en`, `ja`, `ko`, `ru`, `es`)
//! for the DMRun Native Desktop Client.

/// Active UI display language synchronized with `AppConfig.locale`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLocale {
    ZhHans,
    ZhHant,
    En,
    Ja,
    Ko,
    Ru,
    Es,
}

impl UiLocale {
    /// All 7 supported UI locales in display order.
    pub const ALL: [Self; 7] = [
        Self::ZhHans,
        Self::ZhHant,
        Self::En,
        Self::Ja,
        Self::Ko,
        Self::Ru,
        Self::Es,
    ];

    pub fn from_code(code: &str) -> Self {
        let norm = code.trim().to_ascii_lowercase().replace('_', "-");
        if norm == "zh-hant"
            || norm.starts_with("zh-hant-")
            || norm == "zh-tw"
            || norm == "zh-hk"
            || norm == "zh-mo"
        {
            Self::ZhHant
        } else if norm == "zh" || norm.starts_with("zh-") {
            Self::ZhHans
        } else if norm == "en" || norm.starts_with("en-") {
            Self::En
        } else if norm == "ja" || norm.starts_with("ja-") || norm == "jp" {
            Self::Ja
        } else if norm == "ko" || norm.starts_with("ko-") || norm == "kr" {
            Self::Ko
        } else if norm == "ru" || norm.starts_with("ru-") {
            Self::Ru
        } else if norm == "es" || norm.starts_with("es-") {
            Self::Es
        } else {
            Self::ZhHans
        }
    }

    pub fn as_code(self) -> &'static str {
        match self {
            Self::ZhHans => "zh-Hans",
            Self::ZhHant => "zh-Hant",
            Self::En => "en",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::Ru => "ru",
            Self::Es => "es",
        }
    }

    /// Returns true for Chinese locales (`zh-Hans`, `zh-Hant`).
    #[inline]
    pub fn is_zh(self) -> bool {
        matches!(self, Self::ZhHans | Self::ZhHant)
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::ZhHans => Self::ZhHant,
            Self::ZhHant => Self::En,
            Self::En => Self::Ja,
            Self::Ja => Self::Ko,
            Self::Ko => Self::Ru,
            Self::Ru => Self::Es,
            Self::Es => Self::ZhHans,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::ZhHans => "简中",
            Self::ZhHant => "繁中",
            Self::En => "EN",
            Self::Ja => "JA",
            Self::Ko => "KO",
            Self::Ru => "RU",
            Self::Es => "ES",
        }
    }

    pub fn full_label(self) -> &'static str {
        match self {
            Self::ZhHans => "简体中文",
            Self::ZhHant => "繁體中文",
            Self::En => "English",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
            Self::Ru => "Русский",
            Self::Es => "Español",
        }
    }

    /// Pick the localized string for the active language (`ZhHans | ZhHant -> zh`,
    /// all other locales -> `en` for backwards compatibility with bilingual Rust callers).
    #[inline]
    pub fn tr<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::ZhHans | Self::ZhHant => zh,
            Self::En | Self::Ja | Self::Ko | Self::Ru | Self::Es => en,
        }
    }
}

/// Translate DMRun server `/auth/*` error codes and HTTP errors into clear user-facing copy.
pub fn localize_auth_error(locale: UiLocale, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let code = if lower.contains("invalid_code") {
        Some(locale.tr(
            "验证码无效或已过期，请重新获取验证码。",
            "Verification code is invalid or expired. Please request a new code.",
        ))
    } else if lower.contains("invalid_credentials") {
        Some(locale.tr(
            "邮箱或密码错误，请检查后重试。",
            "Invalid email or password. Please check and try again.",
        ))
    } else if lower.contains("weak_password") {
        Some(locale.tr(
            "密码强度不足，请至少输入 8 位字符。",
            "Password is too short. Please use at least 8 characters.",
        ))
    } else if lower.contains("invalid_key") {
        Some(locale.tr(
            "游戏名 / ckey 格式无效（限 1-24 位字母、数字、空格、短横线或下划线，且不可为 guest）。",
            "Invalid game name / ckey (1-24 letters, digits, spaces, hyphens or underscores; cannot start with guest).",
        ))
    } else if lower.contains("account_unavailable") {
        Some(locale.tr(
            "该邮箱或游戏名已被占用或属于保留账号。若您已注册过，请切换「邮箱登录」或通过社区 SSO 登录。",
            "This email or game name is already taken or reserved. Try signing in or using community SSO.",
        ))
    } else if lower.contains("rate_limited") {
        Some(locale.tr(
            "请求过于频繁，请等待 60 秒后再试。",
            "Too many attempts. Please wait 60 seconds and try again.",
        ))
    } else if lower.contains("mail_unavailable") {
        Some(locale.tr(
            "服务器邮件发送服务暂时不可用，请稍后重试或使用社区 SSO 登录。",
            "Server email delivery is temporarily unavailable. Try again later or use community SSO.",
        ))
    } else if lower.contains("storage_unavailable") {
        Some(locale.tr(
            "服务器账号存储暂时不可用，请稍后重试。",
            "Account storage is temporarily unavailable. Please retry.",
        ))
    } else if lower.contains("invalid_input") {
        Some(locale.tr(
            "提交信息格式有误，请检查邮箱地址、6 位验证码、游戏名与密码。",
            "Invalid input. Please check your email, 6-digit code, game name, and password.",
        ))
    } else if lower.contains("session_expired") {
        Some(locale.tr(
            "登录凭证已过期或未登录，请重新登录账号。",
            "Your session has expired or is missing. Please sign in again.",
        ))
    } else if lower.contains("world_ban") {
        Some(locale.tr(
            "您已被该空间站禁止接入。",
            "You are banned from this station.",
        ))
    } else if lower.contains("taken") {
        Some(locale.tr(
            "该游戏名已被占用，请更换游戏名或使用原凭证登录。",
            "This game name is already in use. Choose another name or sign in with your existing token.",
        ))
    } else if lower.contains("network error") || lower.contains("failed:") {
        Some(locale.tr(
            "无法连接到服务器账号接口，请检查网络或代理设置。",
            "Could not reach the server authentication endpoint. Check your network connection.",
        ))
    } else {
        None
    };

    match code {
        Some(friendly) => friendly.to_string(),
        None => raw.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_locales_roundtrip_labels_and_fallback_translations() {
        let cases = [
            ("zh-Hans", UiLocale::ZhHans, "zh-Hans", "简中", "简体中文", true),
            ("zh-Hant", UiLocale::ZhHant, "zh-Hant", "繁中", "繁體中文", true),
            ("zh-TW", UiLocale::ZhHant, "zh-Hant", "繁中", "繁體中文", true),
            ("zh_HK", UiLocale::ZhHant, "zh-Hant", "繁中", "繁體中文", true),
            ("en", UiLocale::En, "en", "EN", "English", false),
            ("en-US", UiLocale::En, "en", "EN", "English", false),
            ("ja", UiLocale::Ja, "ja", "JA", "日本語", false),
            ("ja-JP", UiLocale::Ja, "ja", "JA", "日本語", false),
            ("ko", UiLocale::Ko, "ko", "KO", "한국어", false),
            ("ko-KR", UiLocale::Ko, "ko", "KO", "한국어", false),
            ("ru", UiLocale::Ru, "ru", "RU", "Русский", false),
            ("ru-RU", UiLocale::Ru, "ru", "RU", "Русский", false),
            ("es", UiLocale::Es, "es", "ES", "Español", false),
            ("es-419", UiLocale::Es, "es", "ES", "Español", false),
        ];

        for (raw, expected, code, short, full, is_zh) in cases {
            let parsed = UiLocale::from_code(raw);
            assert_eq!(parsed, expected, "raw={raw}");
            assert_eq!(parsed.as_code(), code);
            assert_eq!(parsed.short_label(), short);
            assert_eq!(parsed.full_label(), full);
            assert_eq!(parsed.is_zh(), is_zh);
            assert_eq!(parsed.tr("中文", "English"), if is_zh { "中文" } else { "English" });
        }

        // Cycling toggle covers all 7 locales and returns to ZhHans.
        let mut cur = UiLocale::ZhHans;
        let mut seen = Vec::new();
        for _ in 0..UiLocale::ALL.len() {
            seen.push(cur);
            cur = cur.toggle();
        }
        assert_eq!(seen, UiLocale::ALL.to_vec());
        assert_eq!(cur, UiLocale::ZhHans);
    }
}
