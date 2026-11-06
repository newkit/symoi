CREATE TABLE ssh_keys (
    id          BIGSERIAL PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE,
    key_type    TEXT NOT NULL,
    public_key  TEXT NOT NULL,
    private_key TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE servers (
    id          BIGSERIAL PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE,
    hostname    TEXT NOT NULL,
    port        INTEGER NOT NULL DEFAULT 22 CHECK (port BETWEEN 1 AND 65535),
    username    TEXT NOT NULL,
    auth_method TEXT NOT NULL CHECK (auth_method IN ('password', 'key')),
    password    TEXT,
    ssh_key_id  BIGINT REFERENCES ssh_keys(id) ON DELETE RESTRICT,
    use_become  BOOLEAN NOT NULL DEFAULT FALSE,
    enabled     BOOLEAN NOT NULL DEFAULT TRUE,
    description TEXT NOT NULL DEFAULT '',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE tasks (
    id               BIGSERIAL PRIMARY KEY,
    name             TEXT NOT NULL UNIQUE,
    kind             TEXT NOT NULL,
    description      TEXT NOT NULL DEFAULT '',
    parameters       JSONB NOT NULL DEFAULT '{}'::jsonb,
    server_ids       BIGINT[] NOT NULL DEFAULT '{}',   -- empty = all servers
    periodic         BOOLEAN NOT NULL DEFAULT TRUE,
    interval_seconds INTEGER CHECK (interval_seconds IS NULL OR interval_seconds >= 30), -- NULL = default
    enabled          BOOLEAN NOT NULL DEFAULT TRUE,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE task_runs (
    id          BIGSERIAL PRIMARY KEY,
    task_id     BIGINT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    server_id   BIGINT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,
    status      TEXT NOT NULL CHECK (status IN ('running', 'success', 'failed')),
    unreachable BOOLEAN NOT NULL DEFAULT FALSE,
    error       TEXT,
    output      TEXT NOT NULL DEFAULT '',
    started_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ,
    duration_ms BIGINT
);
CREATE INDEX task_runs_task_server_idx ON task_runs (task_id, server_id, started_at DESC);
CREATE INDEX task_runs_server_idx ON task_runs (server_id, started_at DESC);

CREATE TABLE results (
    id           BIGSERIAL PRIMARY KEY,
    server_id    BIGINT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    task_id      BIGINT REFERENCES tasks(id) ON DELETE SET NULL,
    run_id       BIGINT REFERENCES task_runs(id) ON DELETE SET NULL,
    kind         TEXT NOT NULL,
    collected_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    data         JSONB NOT NULL
);
CREATE INDEX results_server_kind_idx ON results (server_id, kind, collected_at DESC);

CREATE TABLE log_files (
    id            BIGSERIAL PRIMARY KEY,
    server_id     BIGINT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    run_id        BIGINT REFERENCES task_runs(id) ON DELETE SET NULL,
    path          TEXT NOT NULL,
    collected_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    size_bytes    BIGINT NOT NULL,
    truncated     BOOLEAN NOT NULL DEFAULT FALSE,
    error_count   INTEGER NOT NULL DEFAULT 0,
    warning_count INTEGER NOT NULL DEFAULT 0,
    findings      JSONB NOT NULL DEFAULT '[]'::jsonb,
    content       TEXT NOT NULL
);
CREATE INDEX log_files_server_path_idx ON log_files (server_id, path, collected_at DESC);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value JSONB NOT NULL
);
