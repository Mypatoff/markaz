-- Phase 1: the centre's settings, users and their login sessions, and the audit log.
-- Times are Unix seconds (INTEGER). Never edit this file after a release: add a new migration instead.

-- Exactly one row (id = 1), written by the first-run setup.
CREATE TABLE settings (
    id            INTEGER PRIMARY KEY CHECK (id = 1),
    centre_name   TEXT    NOT NULL,
    language      TEXT    NOT NULL DEFAULT 'uz' CHECK (language IN ('uz', 'ru', 'en')),
    currency      TEXT    NOT NULL DEFAULT 'so''m',
    rounding_step INTEGER NOT NULL DEFAULT 1000 CHECK (rounding_step > 0)
);

CREATE TABLE users (
    id            INTEGER PRIMARY KEY,
    full_name     TEXT    NOT NULL,
    login         TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    password_hash TEXT    NOT NULL,
    role          TEXT    NOT NULL CHECK (role IN ('owner', 'reception', 'teacher')),
    language      TEXT    NOT NULL DEFAULT 'uz' CHECK (language IN ('uz', 'ru', 'en')),
    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at    INTEGER NOT NULL
);

-- The browser keeps a random token; only its SHA-256 is stored here.
CREATE TABLE sessions (
    token_hash TEXT    PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);
CREATE INDEX sessions_user ON sessions (user_id);

CREATE TABLE audit_log (
    id      INTEGER PRIMARY KEY,
    at      INTEGER NOT NULL,
    user_id INTEGER REFERENCES users (id),
    action  TEXT    NOT NULL,
    details TEXT    NOT NULL DEFAULT ''
);
CREATE INDEX audit_log_at ON audit_log (at);
