-- User accounts, login sessions and the audit log.
CREATE TABLE users (
    id                   BIGSERIAL PRIMARY KEY,
    username             TEXT NOT NULL,
    password_hash        TEXT NOT NULL,
    role                 TEXT NOT NULL CHECK (role IN ('admin', 'operator', 'viewer')),
    -- the next login has to set a new password (initial / reset password)
    must_change_password BOOLEAN NOT NULL DEFAULT true,
    -- random password of the initial admin, printed on every start until it
    -- is changed (cleared with the first password change)
    bootstrap_password   TEXT,
    disabled             BOOLEAN NOT NULL DEFAULT false,
    created_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_login_at        TIMESTAMPTZ
);
CREATE UNIQUE INDEX users_username_key ON users (lower(username));

CREATE TABLE sessions (
    -- sha256 of the cookie token (the token itself is never stored)
    token_hash   TEXT PRIMARY KEY,
    user_id      BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at   TIMESTAMPTZ NOT NULL,
    ip           TEXT,
    user_agent   TEXT
);
CREATE INDEX sessions_user_idx ON sessions (user_id);

CREATE TABLE audit_log (
    id       BIGSERIAL PRIMARY KEY,
    at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- acting user (name kept when the account is deleted); NULL = system
    username TEXT,
    ip       TEXT,
    action   TEXT NOT NULL,
    detail   TEXT NOT NULL DEFAULT ''
);
CREATE INDEX audit_log_at_idx ON audit_log (at DESC);
CREATE INDEX audit_log_failed_idx ON audit_log (action, at) WHERE action = 'login_failed';

-- who started a run; NULL = scheduler / automatic follow-up
ALTER TABLE task_runs ADD COLUMN triggered_by TEXT;
