CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY, email TEXT UNIQUE, ckey TEXT NOT NULL UNIQUE, display_key TEXT NOT NULL,
    password_hash TEXT, email_verified INTEGER NOT NULL DEFAULT 0, byond_ckey TEXT UNIQUE,
    byond_display_key TEXT, byond_verified_at INTEGER, created_at INTEGER NOT NULL, last_login_at INTEGER,
    CHECK ((email IS NULL) = (password_hash IS NULL) OR byond_ckey IS NOT NULL),
    CHECK ((byond_ckey IS NULL) = (byond_display_key IS NULL))
);
-- Registration names and linked Hub names share one in-game namespace.
-- Keep the registration name owned after binding so earlier saves stay private.
CREATE TRIGGER IF NOT EXISTS distinct_registration BEFORE INSERT ON users
WHEN EXISTS(SELECT 1 FROM users WHERE byond_ckey=NEW.ckey OR ckey=NEW.byond_ckey)
BEGIN SELECT RAISE(ABORT,'ckey already in use'); END;
CREATE TRIGGER IF NOT EXISTS distinct_binding BEFORE UPDATE OF byond_ckey ON users
WHEN EXISTS(SELECT 1 FROM users WHERE id<>NEW.id AND ckey=NEW.byond_ckey)
BEGIN SELECT RAISE(ABORT,'ckey already in use'); END;
CREATE TABLE IF NOT EXISTS sessions (
    token_hash BLOB PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id),
    expires_at INTEGER NOT NULL, created_at INTEGER NOT NULL, ip TEXT NOT NULL, hub_login INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS session_expiry ON sessions(expires_at);
CREATE TABLE IF NOT EXISTS email_codes (
    email TEXT NOT NULL, purpose TEXT NOT NULL CHECK (purpose IN ('register','reset')),
    code_hash TEXT NOT NULL, expires_at INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0,
    used INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(email, purpose)
);
CREATE TABLE IF NOT EXISTS byond_link_codes (
    code_hash BLOB PRIMARY KEY, user_id INTEGER REFERENCES users(id), byond_ckey TEXT, display_key TEXT,
    direction TEXT NOT NULL CHECK (direction IN ('link','login')), expires_at INTEGER NOT NULL,
    used INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS link_expiry ON byond_link_codes(expires_at);
CREATE TABLE IF NOT EXISTS reserved_keys (ckey TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS sso_links (
    provider TEXT NOT NULL, subject TEXT NOT NULL, user_id INTEGER NOT NULL REFERENCES users(id),
    created_at INTEGER NOT NULL, PRIMARY KEY(provider, subject), UNIQUE(user_id, provider)
);
CREATE TABLE IF NOT EXISTS sso_relinks (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY(user_id, provider)
);
CREATE TABLE IF NOT EXISTS attempts (bucket TEXT NOT NULL, at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS attempts_by_key ON attempts(bucket, at);
CREATE INDEX IF NOT EXISTS attempts_expiry ON attempts(at);
CREATE TABLE IF NOT EXISTS byond_web_sessions (
    session_id TEXT PRIMARY KEY,
    mode TEXT NOT NULL CHECK (mode IN ('login','link')),
    user_id INTEGER REFERENCES users(id),
    peer_ip TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending','verified','consumed','error')),
    ckey TEXT,
    display_key TEXT,
    error TEXT,
    expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS byond_web_expiry ON byond_web_sessions(expires_at);
CREATE TABLE IF NOT EXISTS hub_sso_codes (
    code_hash BLOB PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id),
    server_id TEXT NOT NULL,
    ckey TEXT NOT NULL,
    display_key TEXT NOT NULL,
    byond_ckey TEXT,
    expires_at INTEGER NOT NULL,
    used INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS hub_sso_expiry ON hub_sso_codes(expires_at);
CREATE TABLE IF NOT EXISTS tofu_keys (
    ckey TEXT PRIMARY KEY,
    display_key TEXT NOT NULL,
    pubkey_hex TEXT NOT NULL,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_tofu_pubkey ON tofu_keys(pubkey_hex);
