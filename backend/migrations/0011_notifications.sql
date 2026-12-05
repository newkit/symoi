-- Notifications: channels, what each channel last reported per server, and a
-- delivery log (see src/notify.rs).

CREATE TABLE notification_channels (
    id              BIGSERIAL PRIMARY KEY,
    name            TEXT NOT NULL UNIQUE,
    kind            TEXT NOT NULL CHECK (kind IN ('email', 'webhook', 'ntfy', 'gotify')),
    enabled         BOOLEAN NOT NULL DEFAULT TRUE,
    -- kind specific settings incl. secrets (password / token); the API never returns secrets
    config          JSONB NOT NULL DEFAULT '{}',
    min_severity    TEXT NOT NULL DEFAULT 'warning' CHECK (min_severity IN ('warning', 'critical')),
    notify_recovery BOOLEAN NOT NULL DEFAULT TRUE,
    -- remind about open issues every N minutes; NULL = never
    repeat_minutes  INTEGER CHECK (repeat_minutes IS NULL OR repeat_minutes BETWEEN 5 AND 10080),
    -- "HH:MM" in the local time of the Symoi host; both or none
    quiet_start     TEXT,
    quiet_end       TEXT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- the issues a channel last reported for a server ([{severity, category, subject, message}])
CREATE TABLE notification_state (
    channel_id   BIGINT NOT NULL REFERENCES notification_channels(id) ON DELETE CASCADE,
    server_id    BIGINT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    issues       JSONB NOT NULL DEFAULT '[]',
    last_sent_at TIMESTAMPTZ,
    -- last failed delivery: retried after a pause
    failed_at    TIMESTAMPTZ,
    PRIMARY KEY (channel_id, server_id)
);

CREATE TABLE notification_log (
    id           BIGSERIAL PRIMARY KEY,
    at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    channel_id   BIGINT REFERENCES notification_channels(id) ON DELETE SET NULL,
    channel_name TEXT NOT NULL,
    server_id    BIGINT REFERENCES servers(id) ON DELETE SET NULL,
    server_name  TEXT,
    event        TEXT NOT NULL,   -- problem | recovery | reminder | test
    title        TEXT NOT NULL,
    ok           BOOLEAN NOT NULL,
    error        TEXT
);
CREATE INDEX notification_log_at ON notification_log (at DESC);
