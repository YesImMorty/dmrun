-- DMRun Serverless Cloudflare D1 Schema
-- Apply locally:  wrangler d1 execute dmrun-hub --local --file=./schema.sql
-- Apply remotely: wrangler d1 execute dmrun-hub --remote --file=./schema.sql
--
-- Safe migration notes for existing production D1 databases:
--   - Before `web_url` was added:
--     wrangler d1 execute dmrun-hub --remote --command "ALTER TABLE servers ADD COLUMN web_url TEXT;"
--   - Before BYOND One-Click Login / account binding was added:
--     Recreate `users` with nullable email/ckey/password_hash + byond_* columns,
--     recreate `email_codes` with CHECK (purpose IN ('register', 'reset', 'bind')),
--     and create `byond_auth_sessions` and `byond_auth_tickets`.

CREATE TABLE IF NOT EXISTS servers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    address TEXT NOT NULL,
    web_url TEXT,
    tagline TEXT NOT NULL DEFAULT '',
    banner_url TEXT,
    codebase TEXT NOT NULL DEFAULT 'unknown',
    language TEXT NOT NULL DEFAULT 'en',
    tags_json TEXT NOT NULL DEFAULT '[]',
    players INTEGER NOT NULL DEFAULT 0,
    max_players INTEGER NOT NULL DEFAULT 0,
    auth_mode TEXT NOT NULL DEFAULT 'legacy',
    pubkey_auth INTEGER NOT NULL DEFAULT 0,
    sso_label TEXT,
    online INTEGER NOT NULL DEFAULT 1,
    last_seen_ms INTEGER NOT NULL,
    expires_at_ms INTEGER NOT NULL,
    -- Optional per-server SHA-256 hex hash of a server-scoped Bearer token.
    -- When set, this server may authenticate heartbeats using its dedicated token
    -- in addition to (or instead of) the shared HEARTBEAT_SECRET.
    token_hash TEXT
);

CREATE INDEX IF NOT EXISTS idx_servers_live
    ON servers (online, expires_at_ms, last_seen_ms);

CREATE INDEX IF NOT EXISTS idx_servers_lang_codebase
    ON servers (language, codebase);

CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY,
    email TEXT UNIQUE,
    ckey TEXT UNIQUE,
    display_key TEXT NOT NULL,
    password_hash TEXT,
    email_verified INTEGER NOT NULL DEFAULT 0,
    byond_ckey TEXT UNIQUE,
    byond_display_key TEXT,
    byond_verified_at_ms INTEGER,
    created_at_ms INTEGER NOT NULL,
    last_login_at_ms INTEGER
);

CREATE INDEX IF NOT EXISTS idx_users_email ON users (email);
CREATE INDEX IF NOT EXISTS idx_users_ckey ON users (ckey);
CREATE INDEX IF NOT EXISTS idx_users_byond_ckey ON users (byond_ckey);

CREATE TABLE IF NOT EXISTS email_codes (
    email TEXT NOT NULL,
    purpose TEXT NOT NULL CHECK (purpose IN ('register', 'reset', 'bind')),
    code_hash TEXT NOT NULL,
    sent_at_ms INTEGER NOT NULL,
    expires_at_ms INTEGER NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    used INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (email, purpose)
);

CREATE INDEX IF NOT EXISTS idx_email_codes_expiry
    ON email_codes (expires_at_ms);

CREATE TABLE IF NOT EXISTS byond_auth_sessions (
    session_id TEXT PRIMARY KEY,
    mode TEXT NOT NULL CHECK (mode IN ('login', 'link')),
    user_id TEXT,
    client_ip_hash TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending', 'verified', 'consumed', 'error')),
    byond_ckey TEXT,
    byond_display_key TEXT,
    error TEXT,
    created_at_ms INTEGER NOT NULL,
    expires_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_byond_sessions_ip_status
    ON byond_auth_sessions (client_ip_hash, status, expires_at_ms DESC);

CREATE TABLE IF NOT EXISTS byond_auth_tickets (
    code_hash TEXT PRIMARY KEY,
    byond_ckey TEXT NOT NULL,
    byond_display_key TEXT NOT NULL,
    used INTEGER NOT NULL DEFAULT 0,
    created_at_ms INTEGER NOT NULL,
    expires_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_byond_tickets_expiry
    ON byond_auth_tickets (expires_at_ms);

CREATE TABLE IF NOT EXISTS mirrors (
    id TEXT PRIMARY KEY,
    url TEXT NOT NULL UNIQUE,
    operator TEXT NOT NULL,
    region TEXT NOT NULL DEFAULT 'GLOBAL',
    note TEXT NOT NULL DEFAULT '',
    pubkey_hex TEXT NOT NULL,
    manage_token_hash TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'verified',
    last_verified_ms INTEGER NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_mirrors_region_verified
    ON mirrors (region, last_verified_ms DESC);

CREATE TABLE IF NOT EXISTS rate_limits (
    key TEXT PRIMARY KEY,
    count INTEGER NOT NULL DEFAULT 0,
    window_start_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_rate_limits_window
    ON rate_limits (window_start_ms);

CREATE TABLE IF NOT EXISTS external_identities (
    provider_id TEXT NOT NULL,
    external_sub TEXT NOT NULL,
    user_id TEXT NOT NULL,
    external_ckey TEXT,
    external_email TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (provider_id, external_sub),
    UNIQUE (user_id, provider_id)
);

CREATE INDEX IF NOT EXISTS idx_external_identities_user
    ON external_identities (user_id);

CREATE TABLE IF NOT EXISTS external_auth_sessions (
    session_id TEXT PRIMARY KEY,
    provider_id TEXT NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('login', 'link')),
    user_id TEXT,
    code_verifier TEXT,
    return_mode TEXT NOT NULL CHECK (return_mode IN ('poll', 'web_redirect', 'desktop_callback')),
    return_url TEXT,
    desktop_port INTEGER,
    desktop_state TEXT,
    status TEXT NOT NULL CHECK (status IN ('pending', 'verified', 'consumed', 'error')),
    verified_user_id TEXT,
    error TEXT,
    created_at_ms INTEGER NOT NULL,
    expires_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_external_auth_sessions_expiry
    ON external_auth_sessions (expires_at_ms);
