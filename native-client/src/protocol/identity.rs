use ring::rand::SystemRandom;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use std::fmt;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Prefix domain separator for DMRun Ed25519 TOFU challenge signatures.
pub const TOFU_DOMAIN_V1: &str = "dmrun-tofu-v1";

/// Local Ed25519 keypair identity stored in PKCS#8 v2 format (`identity.pkcs8`).
///
/// Enables zero-server cryptographic authentication (TOFU) without SMTP,
/// passwords, or centralized accounts.
pub struct LocalIdentity {
    keypair: Ed25519KeyPair,
}

impl fmt::Debug for LocalIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalIdentity")
            .field("fingerprint", &self.fingerprint())
            .finish()
    }
}

impl LocalIdentity {
    /// Platform-standard persistent keypair path (`<config_dir>/dmrun-client/identity.pkcs8`).
    pub fn default_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("dmrun-client")
            .join("identity.pkcs8")
    }

    /// Load or generate the persistent identity in the user's standard config directory.
    ///
    /// Headless runs and tests should use [`Self::load_or_create_at`] or
    /// [`Self::generate_ephemeral`] instead so user config is never modified.
    pub fn load_or_create_default() -> Result<Self, String> {
        Self::load_or_create_at(&Self::default_path())
    }

    /// Load an existing PKCS#8 v2 Ed25519 keypair at `path`, or generate and persist
    /// a new one atomically with mode `0600` on Unix.
    pub fn load_or_create_at(path: &Path) -> Result<Self, String> {
        if path.exists() {
            let bytes = std::fs::read(path)
                .map_err(|e| format!("Failed to read identity {}: {e}", path.display()))?;
            return Self::from_pkcs8_bytes(&bytes);
        }

        let rng = SystemRandom::new();
        let doc = Ed25519KeyPair::generate_pkcs8(&rng)
            .map_err(|_| "Failed to generate Ed25519 PKCS#8 keypair".to_string())?;
        let keypair = Ed25519KeyPair::from_pkcs8(doc.as_ref())
            .map_err(|e| format!("Generated invalid Ed25519 PKCS#8 keypair: {e}"))?;

        write_private_key_file(path, doc.as_ref())?;
        Ok(Self { keypair })
    }

    /// Generate an in-memory Ed25519 identity without touching the filesystem.
    pub fn generate_ephemeral() -> Result<Self, String> {
        let rng = SystemRandom::new();
        let doc = Ed25519KeyPair::generate_pkcs8(&rng)
            .map_err(|_| "Failed to generate ephemeral Ed25519 keypair".to_string())?;
        Self::from_pkcs8_bytes(doc.as_ref())
    }

    /// Construct a [`LocalIdentity`] from raw PKCS#8 v2 bytes.
    pub fn from_pkcs8_bytes(pkcs8: &[u8]) -> Result<Self, String> {
        let keypair = Ed25519KeyPair::from_pkcs8(pkcs8)
            .map_err(|e| format!("Invalid Ed25519 PKCS#8 identity file: {e}"))?;
        Ok(Self { keypair })
    }

    /// Raw 32-byte Ed25519 public key.
    pub fn public_key_bytes(&self) -> &[u8] {
        self.keypair.public_key().as_ref()
    }

    /// 64 lowercase hexadecimal characters representing the raw 32-byte public key.
    pub fn pubkey_hex(&self) -> String {
        encode_hex(self.public_key_bytes())
    }

    /// Short human-readable fingerprint display (e.g., `ed25519:a1b2c3d4...e5f6`).
    pub fn fingerprint(&self) -> String {
        let hex = self.pubkey_hex();
        if hex.len() >= 12 {
            format!("ed25519:{}...{}", &hex[..8], &hex[hex.len() - 4..])
        } else {
            format!("ed25519:{hex}")
        }
    }

    /// Sign the canonical TOFU challenge payload `"dmrun-tofu-v1\n<ckey>\n<nonce>"`
    /// and return 128 lowercase hex characters (raw 64-byte Ed25519 signature).
    pub fn sign_tofu_challenge(&self, ckey: &str, nonce: &str) -> String {
        let msg = tofu_challenge_message(ckey, nonce);
        let sig = self.keypair.sign(msg.as_bytes());
        encode_hex(sig.as_ref())
    }
}

/// Canonical UTF-8 message signed during Ed25519 TOFU authentication.
pub fn tofu_challenge_message(ckey: &str, nonce: &str) -> String {
    format!("{TOFU_DOMAIN_V1}\n{ckey}\n{nonce}")
}

/// Verify a hex-encoded Ed25519 TOFU challenge signature against a hex-encoded public key.
pub fn verify_tofu_signature(
    pubkey_hex: &str,
    ckey: &str,
    nonce: &str,
    signature_hex: &str,
) -> Result<(), String> {
    let pubkey = decode_hex(pubkey_hex.trim())?;
    if pubkey.len() != 32 {
        return Err(format!(
            "Invalid Ed25519 public key length: expected 32 bytes, got {}",
            pubkey.len()
        ));
    }
    let sig = decode_hex(signature_hex.trim())?;
    if sig.len() != 64 {
        return Err(format!(
            "Invalid Ed25519 signature length: expected 64 bytes, got {}",
            sig.len()
        ));
    }
    let msg = tofu_challenge_message(ckey, nonce);
    let verifier = UnparsedPublicKey::new(&ED25519, &pubkey);
    verifier
        .verify(msg.as_bytes(), &sig)
        .map_err(|_| "Ed25519 TOFU signature verification failed".to_string())
}

/// DMRun canonical ckey normalization (matches `dmrun_core::keys::ckey`).
pub fn normalize_ckey(key: &str) -> String {
    key.chars()
        .filter(|c| c.is_alphanumeric() || *c == '@')
        .collect::<String>()
        .to_lowercase()
}

pub fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn decode_hex(hex: &str) -> Result<Vec<u8>, String> {
    if !hex.is_ascii() || hex.len() % 2 != 0 {
        return Err("Invalid hexadecimal string length or encoding".to_string());
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    for chunk in hex.as_bytes().chunks_exact(2) {
        let s = std::str::from_utf8(chunk).map_err(|_| "Non-UTF8 hex input".to_string())?;
        let byte = u8::from_str_radix(s, 16)
            .map_err(|_| format!("Invalid hexadecimal byte '{s}'"))?;
        out.push(byte);
    }
    Ok(out)
}

fn write_private_key_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "Failed to create identity directory {}: {e}",
                parent.display()
            )
        })?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("Failed to create identity file {}: {e}", path.display()))?;
        file.write_all(bytes)
            .map_err(|e| format!("Failed to write identity file {}: {e}", path.display()))?;
        file.sync_all()
            .map_err(|e| format!("Failed to flush identity file {}: {e}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| {
            format!(
                "Failed to set 0600 permissions on {}: {e}",
                path.display()
            )
        })?;
        Ok(())
    }

    #[cfg(not(unix))]
    {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
            .map_err(|e| format!("Failed to create identity file {}: {e}", path.display()))?;
        file.write_all(bytes)
            .map_err(|e| format!("Failed to write identity file {}: {e}", path.display()))?;
        file.sync_all()
            .map_err(|e| format!("Failed to flush identity file {}: {e}", path.display()))?;
        Ok(())
    }
}
