-- Muted alarms: an issue category of a server (or '*' = all alarms of the
-- server) is ignored for the status color until muted_until.
CREATE TABLE mutes (
    id          BIGSERIAL PRIMARY KEY,
    server_id   BIGINT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    category    TEXT NOT NULL,
    muted_until TIMESTAMPTZ,              -- NULL = indefinitely
    reason      TEXT NOT NULL DEFAULT '',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (server_id, category)
);
