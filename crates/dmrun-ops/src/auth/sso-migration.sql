-- Allow SSO identities to exist without local credentials or a BYOND binding.
-- Keep the users table name and IDs referenced by sessions and BYOND tickets.
CREATE TABLE users_new (
    id INTEGER PRIMARY KEY, email TEXT UNIQUE, ckey TEXT NOT NULL UNIQUE, display_key TEXT NOT NULL,
    password_hash TEXT, email_verified INTEGER NOT NULL DEFAULT 0, byond_ckey TEXT UNIQUE,
    byond_display_key TEXT, byond_verified_at INTEGER, created_at INTEGER NOT NULL, last_login_at INTEGER,
    CHECK ((email IS NULL) = (password_hash IS NULL) OR byond_ckey IS NOT NULL),
    CHECK ((byond_ckey IS NULL) = (byond_display_key IS NULL))
);
INSERT INTO users_new SELECT * FROM users;
DROP TABLE users;
ALTER TABLE users_new RENAME TO users;
