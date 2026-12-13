//! The executable hook receives JSON on stdin. Curl transports receive
//! credentials on stdin, keeping them out of process arguments.
use anyhow::{bail, Context};
use serde_json::json;
use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(super) enum Mailer {
    Disabled,
    Dev,
    Command(String),
    Resend {
        url: String,
        from: String,
        key: String,
    },
    Smtp {
        url: String,
        from: String,
        user: Option<String>,
        pass: Option<String>,
    },
}
impl Mailer {
    pub fn configured() -> anyhow::Result<Self> {
        let env = |key| dmrun_core::settings::env_var(key).ok().filter(|v| !v.is_empty());
        if let Some(cmd) = env("DMRUN_MAIL_CMD") {
            return Ok(Self::Command(cmd));
        }
        let resend_key = match dmrun_core::settings::env_var("DMRUN_RESEND_API_KEY") {
            Ok(key) if !key.is_empty() => Some(key),
            Ok(_) | Err(std::env::VarError::NotPresent) => None,
            Err(_) => bail!("invalid DMRUN_RESEND_API_KEY"),
        };
        if let Some(key) = resend_key {
            let from = env("DMRUN_RESEND_FROM")
                .or_else(|| env("DMRUN_SMTP_FROM"))
                .context("Resend requires DMRUN_RESEND_FROM or DMRUN_SMTP_FROM")?;
            let base =
                env("DMRUN_RESEND_API_BASE").unwrap_or_else(|| "https://api.resend.com".into());
            return Self::resend(&base, &from, key);
        }
        if let Some(host) = env("DMRUN_SMTP_HOST") {
            if !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
            {
                bail!("invalid DMRUN_SMTP_HOST");
            }
            let tls = env("DMRUN_SMTP_TLS").unwrap_or_else(|| "starttls".into());
            let (scheme, default_port) = match tls.as_str() {
                "tls" | "implicit" => ("smtps", 465u16),
                "starttls" => ("smtp", 587),
                _ => bail!("DMRUN_SMTP_TLS must be starttls or tls"),
            };
            let port = env("DMRUN_SMTP_PORT")
                .map(|p| p.parse::<u16>())
                .transpose()?
                .unwrap_or(default_port);
            let from = env("DMRUN_SMTP_FROM").context("SMTP requires DMRUN_SMTP_FROM")?;
            super::email(&from).map_err(|_| anyhow::anyhow!("invalid DMRUN_SMTP_FROM"))?;
            let (user, pass) = (env("DMRUN_SMTP_USER"), env("DMRUN_SMTP_PASS"));
            if user.is_some() != pass.is_some()
                || user
                    .iter()
                    .chain(&pass)
                    .any(|s| s.chars().any(char::is_control))
            {
                bail!("invalid SMTP credentials");
            }
            return Ok(Self::Smtp {
                url: format!("{scheme}://{host}:{port}"),
                from,
                user,
                pass,
            });
        }
        Ok(if env("DMRUN_AUTH_DEV_CODES").as_deref() == Some("1") {
            Self::Dev
        } else {
            Self::Disabled
        })
    }
    pub fn available(&self) -> bool {
        !matches!(self, Self::Disabled)
    }
    pub(super) fn resend(base: &str, from: &str, key: String) -> anyhow::Result<Self> {
        if key.is_empty() || key.chars().any(|c| c.is_control() || c.is_whitespace()) {
            bail!("invalid DMRUN_RESEND_API_KEY");
        }
        let base = super::http_url(base)
            .filter(|url| url.query().is_none())
            .context("invalid DMRUN_RESEND_API_BASE")?;
        let from = resend_sender(from).context("invalid Resend sender address")?;
        Ok(Self::Resend {
            url: format!("{}/emails", base.as_str().trim_end_matches('/')),
            from: from.to_owned(),
            key,
        })
    }
    pub fn send(&self, email: &str, purpose: &str, code: &str) -> anyhow::Result<()> {
        match self {
            Self::Disabled => bail!("mail unavailable"),
            Self::Dev => {
                eprintln!("[auth/dev] {purpose} {email}: {code}");
                Ok(())
            }
            Self::Command(cmd) => run(
                Command::new(cmd),
                &format!("{}\n", json!({"email":email,"purpose":purpose,"code":code})),
            ),
            Self::Resend { url, from, key } => send_resend(url, from, key, email, purpose, code),
            Self::Smtp {
                url,
                from,
                user,
                pass,
            } => {
                let mut mail = tempfile::NamedTempFile::new()?;
                write!(mail,"From: {from}\r\nTo: {email}\r\nSubject: DMRun {purpose} code\r\n\r\n{code}\r\n")?;
                mail.flush()?;
                let mut cmd = Command::new("curl");
                cmd.args([
                    "-q",
                    "--silent",
                    "--ssl-reqd",
                    "--max-time",
                    "15",
                    "--url",
                    url,
                    "--mail-from",
                    from,
                    "--mail-rcpt",
                    email,
                    "--upload-file",
                ])
                .arg(mail.path())
                .args(["--config", "-"]);
                let mut config = String::new();
                if let (Some(user), Some(pass)) = (user, pass) {
                    config = curl_option("user", &format!("{user}:{pass}"));
                }
                run(cmd, &config)
            }
        }
    }
}
fn resend_sender(from: &str) -> Option<&str> {
    if from.chars().any(char::is_control) {
        return None;
    }
    let from = from.trim();
    let address = if let Some((name, address)) = from.split_once('<') {
        if name.trim().is_empty() || name.contains(['>', ',', ';']) {
            return None;
        }
        address.strip_suffix('>')?
    } else {
        from
    };
    super::email(address).ok()?;
    Some(from)
}

fn curl_option(name: &str, value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("{name} = \"{escaped}\"\n")
}

fn send_resend(
    url: &str,
    from: &str,
    key: &str,
    to: &str,
    purpose: &str,
    code: &str,
) -> anyhow::Result<()> {
    let subject = match purpose {
        "register" => "DMRun 邮箱验证码 · Email verification code",
        "reset" => "DMRun 密码重置验证码 · Password reset code",
        _ => bail!("invalid email code purpose"),
    };
    anyhow::ensure!(
        code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()),
        "invalid email code"
    );
    let minutes = super::EMAIL_CODE_TTL / 60;
    let payload = json!({
        "from": from, "to": [to], "subject": subject,
        "text": format!("{subject}\n\n验证码 / Code: {code}\n\n验证码在 {minutes} 分钟内有效。\nThis code expires in {minutes} minutes."),
        "html": format!("<div style=\"font-family:system-ui,sans-serif\"><h2>{subject}</h2><p>验证码 / Code</p><p style=\"font: bold 28px monospace; letter-spacing: .15em\">{code}</p><p lang=\"zh-Hans\">验证码在 {minutes} 分钟内有效。</p><p lang=\"en\">This code expires in {minutes} minutes.</p></div>"),
    });
    let config = curl_option("header", &format!("Authorization: Bearer {key}"))
        + &curl_option("data-raw", &payload.to_string());
    let mut cmd = Command::new("curl");
    // Curl accepts only lowercase http_proxy for HTTP URLs. Service
    // configuration can also supply the uppercase spelling.
    if dmrun_core::settings::env_var_os("http_proxy").is_none() {
        if let Some(proxy) = dmrun_core::settings::env_var_os("HTTP_PROXY") {
            cmd.env("http_proxy", proxy);
        }
    }
    let mut child = cmd
        .args([
            "-q",
            "-sS",
            "--fail-with-body",
            "--max-time",
            "15",
            "--globoff",
            "--url",
            url,
            "--header",
            "Content-Type: application/json",
            "-K",
            "-",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{http_code}",
        ])
        .env_remove("DMRUN_RESEND_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let write = child.stdin.take().unwrap().write_all(config.as_bytes());
    let result = child.wait_with_output()?;
    write?;
    anyhow::ensure!(
        result.status.success() && result.stdout.len() == 3 && result.stdout[0] == b'2',
        "Resend mail delivery failed"
    );
    Ok(())
}

fn run(mut cmd: Command, input: &str) -> anyhow::Result<()> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let write = child.stdin.take().unwrap().write_all(input.as_bytes());
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait()? {
            write?;
            if status.success() {
                return Ok(());
            }
            bail!("mail delivery failed");
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait()?;
            bail!("mail delivery timed out");
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}
