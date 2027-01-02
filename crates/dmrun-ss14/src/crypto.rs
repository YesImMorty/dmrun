//! SS14 / RobustToolbox handshake and transport cryptography.
//!
//! Implements:
//! - Ephemeral X25519 keypair + libsodium `crypto_box_seal` unsealing
//!   (`ServerKeyPair`) for `MsgEncryptionRequest` / `MsgEncryptionResponse`.
//! - Auth server session hash (`SHA256(shared_secret || server_pub_key)` in
//!   base64url without padding) for `auth.spacestation14.com/api/session/hasJoined`.
//! - Per-connection AEAD transport encryption (`NetEncryption`) using
//!   XChaCha20-Poly1305 IETF with parity-separated 64-bit nonce counters and
//!   sliding-window replay protection.

use std::fmt;

use anyhow::{anyhow, bail, Result};
use base64::engine::general_purpose::{STANDARD as BASE64_STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use crypto_box::aead::rand_core::RngCore;
use crypto_box::aead::OsRng;
use crypto_box::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};

/// Size in bytes of the shared secret negotiated in `MsgEncryptionResponse`.
pub const SHARED_SECRET_LEN: usize = 32;

/// Size in bytes of the server verify token in `MsgEncryptionRequest`.
pub const VERIFY_TOKEN_LEN: usize = 4;

/// Size in bytes of the plaintext inside `MsgEncryptionResponse.sealedData`
/// (`shared_secret(32) || verify_token(4)`).
pub const SEALED_RESPONSE_PLAINTEXT_LEN: usize = SHARED_SECRET_LEN + VERIFY_TOKEN_LEN;

/// Size in bytes of `MsgEncryptionResponse.sealedData`
/// (`ephemeral_pk(32) + plaintext(36) + poly1305_tag(16)`).
pub const SEALED_RESPONSE_LEN: usize = 32 + SEALED_RESPONSE_PLAINTEXT_LEN + 16;

/// Per-packet AEAD wire overhead: 8-byte `u64_le` nonce counter + 16-byte Poly1305 tag.
pub const AEAD_OVERHEAD_BYTES: usize = 8 + 16;

/// Number of 64-bit words in the UDP replay-protection sliding window (`64 * 64 = 4096` nonces, 512 B/peer).
const REPLAY_WINDOW_WORDS: usize = 64;

/// Sliding-window width (in distinct parity-aligned nonces) for UDP replay protection.
pub const REPLAY_WINDOW_SIZE: u64 = (REPLAY_WINDOW_WORDS as u64) * 64;

/// Structured failure reason returned by [`NetEncryption::decrypt_typed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecryptErrorKind {
    /// Wire packet is shorter than [`AEAD_OVERHEAD_BYTES`].
    TooShort,
    /// Nonce parity does not match peer role (e.g. reflection attack).
    InvalidParity,
    /// Nonce was already seen or fell behind the 4096-nonce sliding window.
    Replay,
    /// XChaCha20-Poly1305 authentication tag verification failed (tampered/corrupted/wrong key).
    AuthenticationFailed,
}

/// Ephemeral X25519 keypair advertised in `GET /info` and used to unseal
/// client `MsgEncryptionResponse` packets.
pub struct ServerKeyPair {
    secret: SecretKey,
    public: PublicKey,
}

impl fmt::Debug for ServerKeyPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerKeyPair")
            .field("public_key_b64", &self.public_key_b64())
            .finish_non_exhaustive()
    }
}

impl ServerKeyPair {
    /// Generate a fresh random X25519 server keypair using OS randomness.
    pub fn generate() -> Self {
        let secret = SecretKey::generate(&mut OsRng);
        let public = secret.public_key();
        Self { secret, public }
    }

    /// Construct a keypair from a 32-byte X25519 secret key (useful for deterministic tests).
    pub fn from_secret_bytes(bytes: [u8; 32]) -> Self {
        let secret = SecretKey::from(bytes);
        let public = secret.public_key();
        Self { secret, public }
    }

    /// Raw 32-byte X25519 public key.
    #[inline]
    pub fn public_key_bytes(&self) -> [u8; 32] {
        *self.public.as_bytes()
    }

    /// Underlying `crypto_box::PublicKey`.
    #[inline]
    pub fn public_key(&self) -> &PublicKey {
        &self.public
    }

    /// Standard Base64-encoded 32-byte public key for `GET /info` (`auth.public_key`).
    pub fn public_key_b64(&self) -> String {
        BASE64_STANDARD.encode(self.public.as_bytes())
    }

    /// Unseal a libsodium `crypto_box_seal` ciphertext (ephemeral X25519 +
    /// BLAKE2b-24B nonce + XSalsa20-Poly1305).
    pub fn unseal(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        self.secret
            .unseal(sealed)
            .map_err(|_| anyhow!("failed to unseal X25519 sealed box"))
    }

    /// Unseal a client's 84-byte `MsgEncryptionResponse.sealedData`, validate its
    /// 4-byte `verify_token`, and return the 32-byte `shared_secret`.
    pub fn unseal_encryption_response(
        &self,
        sealed: &[u8],
        expected_verify_token: &[u8; VERIFY_TOKEN_LEN],
    ) -> Result<[u8; SHARED_SECRET_LEN]> {
        if sealed.len() != SEALED_RESPONSE_LEN {
            bail!(
                "invalid sealed encryption response length: got {}, expected {}",
                sealed.len(),
                SEALED_RESPONSE_LEN
            );
        }
        let plaintext = self.unseal(sealed)?;
        if plaintext.len() != SEALED_RESPONSE_PLAINTEXT_LEN {
            bail!(
                "invalid unsealed encryption response length: got {}, expected {}",
                plaintext.len(),
                SEALED_RESPONSE_PLAINTEXT_LEN
            );
        }
        let mut diff = 0u8;
        for (a, b) in plaintext[SHARED_SECRET_LEN..]
            .iter()
            .zip(expected_verify_token.iter())
        {
            diff |= a ^ b;
        }
        if diff != 0 {
            bail!("encryption response verify token mismatch");
        }
        let mut shared_secret = [0u8; SHARED_SECRET_LEN];
        shared_secret.copy_from_slice(&plaintext[..SHARED_SECRET_LEN]);
        Ok(shared_secret)
    }
}

/// Seal `plaintext` to a server's 32-byte X25519 public key using libsodium
/// `crypto_box_seal` (helper for client emulation and roundtrip testing).
pub fn seal_to_public_key(server_pub_key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>> {
    let pk = PublicKey::from(*server_pub_key);
    pk.seal(&mut OsRng, plaintext)
        .map_err(|_| anyhow!("failed to seal X25519 sealed box"))
}

/// Compute `URL_SAFE_NO_PAD.encode(SHA256(shared_secret || server_pub_key))`
/// for `GET /api/session/hasJoined?hash=...`.
pub fn auth_hash_b64url(shared_secret: &[u8; 32], server_pub_key: &[u8; 32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(shared_secret);
    hasher.update(server_pub_key);
    let digest = hasher.finalize();
    URL_SAFE_NO_PAD.encode(digest)
}

/// Generate a cryptographically random 4-byte verify token for `MsgEncryptionRequest`.
pub fn random_verify_token() -> [u8; VERIFY_TOKEN_LEN] {
    let mut token = [0u8; VERIFY_TOKEN_LEN];
    OsRng.fill_bytes(&mut token);
    token
}

/// Per-peer AEAD XChaCha20-Poly1305 IETF transport encryption matching
/// RobustToolbox `NetEncryption`.
///
/// Wire format (`plaintext.len() + 24` bytes):
/// `[u64_le nonce_counter][ciphertext || 16-byte Poly1305 tag]`
///
/// Nonce parity separation:
/// - Server (`is_server = true`): starts `send_nonce = 0`, increments `+= 2`
///   before each encrypt (`2, 4, 6, ...`); expects incoming client nonces to be
///   odd (`>= 1`).
/// - Client (`is_server = false`): starts `send_nonce = 1`, increments `+= 2`
///   before each encrypt (`3, 5, 7, ...`); expects incoming server nonces to be
///   even (`>= 2`).
pub struct NetEncryption {
    cipher: XChaCha20Poly1305,
    is_server: bool,
    send_nonce: u64,
    highest_recv_idx: Option<u64>,
    replay_window: [u64; REPLAY_WINDOW_WORDS],
}

impl fmt::Debug for NetEncryption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetEncryption")
            .field("is_server", &self.is_server)
            .field("send_nonce", &self.send_nonce)
            .field("highest_recv_idx", &self.highest_recv_idx)
            .finish_non_exhaustive()
    }
}

impl NetEncryption {
    /// Create a server-side `NetEncryption` (sends even nonces `2, 4, 6, ...`,
    /// accepts odd client nonces `>= 1`).
    pub fn new_server(shared_secret: &[u8; SHARED_SECRET_LEN]) -> Self {
        Self::new(shared_secret, true)
    }

    /// Create a client-side `NetEncryption` (sends odd nonces `3, 5, 7, ...`,
    /// accepts even server nonces `>= 2`).
    pub fn new_client(shared_secret: &[u8; SHARED_SECRET_LEN]) -> Self {
        Self::new(shared_secret, false)
    }

    /// Create a `NetEncryption` instance for either server or client role.
    pub fn new(shared_secret: &[u8; SHARED_SECRET_LEN], is_server: bool) -> Self {
        let cipher = XChaCha20Poly1305::new(shared_secret.into());
        Self {
            cipher,
            is_server,
            send_nonce: if is_server { 0 } else { 1 },
            highest_recv_idx: None,
            replay_window: [0u64; REPLAY_WINDOW_WORDS],
        }
    }

    /// Whether this side uses the server role (even outgoing nonces).
    #[inline]
    pub fn is_server(&self) -> bool {
        self.is_server
    }

    /// Last nonce counter sent (0 for server or 1 for client before first encrypt).
    #[inline]
    pub fn last_send_nonce(&self) -> u64 {
        self.send_nonce
    }

    #[inline]
    fn make_xnonce(counter: u64) -> XNonce {
        let mut nonce = [0u8; 24];
        nonce[..8].copy_from_slice(&counter.to_le_bytes());
        XNonce::from(nonce)
    }

    /// Encrypt `plaintext` using XChaCha20-Poly1305 with empty AAD and return
    /// `[u64_le nonce_counter][ciphertext || 16B tag]`.
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let next_nonce = self
            .send_nonce
            .checked_add(2)
            .ok_or_else(|| anyhow!("AEAD send nonce counter exhausted"))?;
        let xnonce = Self::make_xnonce(next_nonce);
        let ct = self
            .cipher
            .encrypt(&xnonce, plaintext)
            .map_err(|_| anyhow!("XChaCha20-Poly1305 encryption failed"))?;
        self.send_nonce = next_nonce;

        let mut out = Vec::with_capacity(8 + ct.len());
        out.extend_from_slice(&next_nonce.to_le_bytes());
        out.extend_from_slice(&ct);
        Ok(out)
    }

    #[inline]
    fn has_seen_bit(&self, idx: u64) -> bool {
        let slot = (idx & (REPLAY_WINDOW_SIZE - 1)) as usize;
        (self.replay_window[slot >> 6] & (1u64 << (slot & 63))) != 0
    }

    #[inline]
    fn set_seen_bit(&mut self, idx: u64) {
        let slot = (idx & (REPLAY_WINDOW_SIZE - 1)) as usize;
        self.replay_window[slot >> 6] |= 1u64 << (slot & 63);
    }

    #[inline]
    fn clear_seen_bit(&mut self, idx: u64) {
        let slot = (idx & (REPLAY_WINDOW_SIZE - 1)) as usize;
        self.replay_window[slot >> 6] &= !(1u64 << (slot & 63));
    }

    /// Decrypt `[u64_le nonce_counter][ciphertext || 16B tag]`, returning a
    /// structured [`DecryptErrorKind`] so callers can distinguish benign replays
    /// from genuine Poly1305 authentication failures.
    ///
    /// Replay state is only updated after authentication succeeds so forged packets
    /// cannot advance the window.
    pub fn decrypt_typed(
        &mut self,
        packet: &[u8],
    ) -> std::result::Result<Vec<u8>, DecryptErrorKind> {
        if packet.len() < AEAD_OVERHEAD_BYTES {
            return Err(DecryptErrorKind::TooShort);
        }

        let mut counter_bytes = [0u8; 8];
        counter_bytes.copy_from_slice(&packet[..8]);
        let counter = u64::from_le_bytes(counter_bytes);

        let nonce_idx = if self.is_server {
            if (counter & 1) != 1 {
                return Err(DecryptErrorKind::InvalidParity);
            }
            (counter - 1) >> 1
        } else {
            if (counter & 1) != 0 || counter < 2 {
                return Err(DecryptErrorKind::InvalidParity);
            }
            (counter >> 1) - 1
        };

        if let Some(max_idx) = self.highest_recv_idx {
            if nonce_idx <= max_idx {
                let diff = max_idx - nonce_idx;
                if diff >= REPLAY_WINDOW_SIZE || self.has_seen_bit(nonce_idx) {
                    return Err(DecryptErrorKind::Replay);
                }
            }
        }

        let xnonce = Self::make_xnonce(counter);
        let plaintext = self
            .cipher
            .decrypt(&xnonce, &packet[8..])
            .map_err(|_| DecryptErrorKind::AuthenticationFailed)?;

        match self.highest_recv_idx {
            None => {
                self.highest_recv_idx = Some(nonce_idx);
                self.set_seen_bit(nonce_idx);
            }
            Some(max_idx) if nonce_idx > max_idx => {
                let advance = nonce_idx - max_idx;
                if advance >= REPLAY_WINDOW_SIZE {
                    self.replay_window.fill(0);
                } else {
                    for k in (max_idx + 1)..nonce_idx {
                        self.clear_seen_bit(k);
                    }
                }
                self.set_seen_bit(nonce_idx);
                self.highest_recv_idx = Some(nonce_idx);
            }
            Some(_) => {
                self.set_seen_bit(nonce_idx);
            }
        }

        Ok(plaintext)
    }

    /// Decrypt `[u64_le nonce_counter][ciphertext || 16B tag]`, enforcing
    /// nonce parity, Poly1305 authentication, and sliding-window replay protection.
    ///
    /// Replay state is only updated after authentication succeeds so forged packets
    /// cannot advance the window.
    pub fn decrypt(&mut self, packet: &[u8]) -> Result<Vec<u8>> {
        self.decrypt_typed(packet).map_err(|kind| match kind {
            DecryptErrorKind::TooShort => anyhow!(
                "encrypted packet too short: got {} bytes, minimum {}",
                packet.len(),
                AEAD_OVERHEAD_BYTES
            ),
            DecryptErrorKind::InvalidParity => {
                let counter = u64::from_le_bytes(packet[..8].try_into().unwrap_or([0; 8]));
                if self.is_server {
                    anyhow!("invalid client nonce parity: expected odd >= 1, got {counter}")
                } else {
                    anyhow!("invalid server nonce parity: expected even >= 2, got {counter}")
                }
            }
            DecryptErrorKind::Replay => {
                let counter = u64::from_le_bytes(packet[..8].try_into().unwrap_or([0; 8]));
                anyhow!("replayed or stale nonce {counter}")
            }
            DecryptErrorKind::AuthenticationFailed => {
                anyhow!("XChaCha20-Poly1305 authentication failed")
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x25519_sealed_box_roundtrip_and_verify_token() {
        let server_kp = ServerKeyPair::generate();
        let pub_bytes = server_kp.public_key_bytes();
        assert_eq!(
            BASE64_STANDARD.decode(server_kp.public_key_b64()).unwrap(),
            pub_bytes
        );

        let shared_secret = [0x42u8; SHARED_SECRET_LEN];
        let verify_token = random_verify_token();

        let mut payload = Vec::with_capacity(SEALED_RESPONSE_PLAINTEXT_LEN);
        payload.extend_from_slice(&shared_secret);
        payload.extend_from_slice(&verify_token);

        let sealed = server_kp
            .public_key()
            .seal(&mut OsRng, &payload)
            .expect("seal succeeds");
        assert_eq!(sealed.len(), SEALED_RESPONSE_LEN);

        let unsealed = server_kp.unseal(&sealed).expect("raw unseal succeeds");
        assert_eq!(unsealed, payload);

        let extracted = server_kp
            .unseal_encryption_response(&sealed, &verify_token)
            .expect("response unseal succeeds");
        assert_eq!(extracted, shared_secret);

        let mut bad_token = verify_token;
        bad_token[0] ^= 0xFF;
        assert!(server_kp
            .unseal_encryption_response(&sealed, &bad_token)
            .is_err());

        let mut tampered = sealed.clone();
        tampered[40] ^= 0x01;
        assert!(server_kp.unseal(&tampered).is_err());
    }

    #[test]
    fn auth_hash_b64url_is_deterministic_and_url_safe() {
        let secret = [0x11u8; 32];
        let pub_key = [0x22u8; 32];

        let h1 = auth_hash_b64url(&secret, &pub_key);
        let h2 = auth_hash_b64url(&secret, &pub_key);
        assert_eq!(h1, h2);
        // SHA-256 is 32 bytes -> 43 base64url chars without padding.
        assert_eq!(h1.len(), 43);
        assert!(!h1.contains('='));
        assert!(!h1.contains('+'));
        assert!(!h1.contains('/'));

        let decoded = URL_SAFE_NO_PAD.decode(&h1).unwrap();
        let mut expected = Sha256::new();
        expected.update(secret);
        expected.update(pub_key);
        assert_eq!(decoded, expected.finalize().as_slice());

        // Different order must produce a different digest.
        assert_ne!(h1, auth_hash_b64url(&pub_key, &secret));
    }

    #[test]
    fn net_encryption_parity_roundtrip_tamper_and_replay_rejection() {
        let secret = [0xABu8; 32];
        let mut server = NetEncryption::new_server(&secret);
        let mut client = NetEncryption::new_client(&secret);

        // Server sends even nonces: 2, 4, 6
        let s1 = server.encrypt(b"hello client 1").unwrap();
        let s2 = server.encrypt(b"hello client 2").unwrap();
        let s3 = server.encrypt(b"").unwrap();
        assert_eq!(u64::from_le_bytes(s1[..8].try_into().unwrap()), 2);
        assert_eq!(u64::from_le_bytes(s2[..8].try_into().unwrap()), 4);
        assert_eq!(u64::from_le_bytes(s3[..8].try_into().unwrap()), 6);
        assert_eq!(s1.len(), b"hello client 1".len() + AEAD_OVERHEAD_BYTES);
        assert_eq!(s3.len(), AEAD_OVERHEAD_BYTES);

        // Client sends odd nonces: 3, 5
        let c1 = client.encrypt(b"hello server 1").unwrap();
        let c2 = client.encrypt(b"hello server 2").unwrap();
        assert_eq!(u64::from_le_bytes(c1[..8].try_into().unwrap()), 3);
        assert_eq!(u64::from_le_bytes(c2[..8].try_into().unwrap()), 5);

        // Out-of-order UDP delivery within window works
        assert_eq!(client.decrypt(&s2).unwrap(), b"hello client 2");
        assert_eq!(client.decrypt(&s1).unwrap(), b"hello client 1");
        assert_eq!(client.decrypt(&s3).unwrap(), b"");

        // Replays are strictly rejected
        assert!(client.decrypt(&s1).is_err());
        assert!(client.decrypt(&s2).is_err());

        // Server decrypts client packets
        assert_eq!(server.decrypt(&c1).unwrap(), b"hello server 1");
        assert_eq!(server.decrypt(&c2).unwrap(), b"hello server 2");
        assert!(server.decrypt(&c1).is_err());

        // Wrong-parity reflection attack is rejected
        assert!(server.decrypt(&s1).is_err());
        assert!(client.decrypt(&c1).is_err());

        // Tampered ciphertext or forged high nonce must fail AND NOT advance replay window
        let mut forged = server.encrypt(b"valid next").unwrap();
        let valid_next = forged.clone();
        forged[..8].copy_from_slice(&1_000_000u64.to_le_bytes());
        assert!(client.decrypt(&forged).is_err());
        // Valid packet with nonce 8 must still succeed!
        assert_eq!(client.decrypt(&valid_next).unwrap(), b"valid next");

        let mut tampered_tag = client.encrypt(b"tamper me").unwrap();
        let last = tampered_tag.len() - 1;
        tampered_tag[last] ^= 0x80;
        assert_eq!(
            server.decrypt_typed(&tampered_tag),
            Err(DecryptErrorKind::AuthenticationFailed)
        );
    }

    #[test]
    fn net_encryption_4096_replay_window_handles_500_plus_and_boundary_reordering() {
        let secret = [0x3Cu8; 32];
        let mut sender = NetEncryption::new_client(&secret);
        let mut receiver = NetEncryption::new_server(&secret);

        // Encrypt 600 packets, hold packet #0 and packet #50, deliver the rest first.
        let mut packets = Vec::with_capacity(600);
        for i in 0..600u32 {
            packets.push(sender.encrypt(&i.to_le_bytes()).unwrap());
        }

        for (i, pkt) in packets.iter().enumerate() {
            if i == 0 || i == 50 {
                continue;
            }
            assert_eq!(receiver.decrypt(pkt).unwrap(), (i as u32).to_le_bytes());
        }

        // Delayed packets arriving after 599 intervening packets must still decrypt cleanly!
        assert_eq!(receiver.decrypt(&packets[50]).unwrap(), 50u32.to_le_bytes());
        assert_eq!(receiver.decrypt(&packets[0]).unwrap(), 0u32.to_le_bytes());

        // Replaying either must now return Replay.
        assert_eq!(
            receiver.decrypt_typed(&packets[50]),
            Err(DecryptErrorKind::Replay)
        );
        assert_eq!(
            receiver.decrypt_typed(&packets[0]),
            Err(DecryptErrorKind::Replay)
        );

        // Test exact 4096-nonce window boundary:
        // Hold packet at index 600 (`held_stale`) and index 601 (`held_edge`),
        // then advance highest_recv_idx to 600 + 4096 = 4696.
        let held_stale = sender.encrypt(b"stale-at-4096").unwrap(); // idx 600
        let held_edge = sender.encrypt(b"edge-at-4095").unwrap(); // idx 601
        for _ in 602..4696 {
            let _ = sender.encrypt(b"skip").unwrap();
        }
        let latest = sender.encrypt(b"latest-4696").unwrap(); // idx 4696
        assert_eq!(receiver.decrypt(&latest).unwrap(), b"latest-4696");

        // diff = 4696 - 601 = 4095 (< 4096) -> MUST succeed!
        assert_eq!(receiver.decrypt(&held_edge).unwrap(), b"edge-at-4095");
        assert_eq!(
            receiver.decrypt_typed(&held_edge),
            Err(DecryptErrorKind::Replay)
        );

        // diff = 4696 - 600 = 4096 (>= 4096) -> MUST be rejected as stale Replay!
        assert_eq!(
            receiver.decrypt_typed(&held_stale),
            Err(DecryptErrorKind::Replay)
        );
    }
}
