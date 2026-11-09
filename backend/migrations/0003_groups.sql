-- Server groups (many-to-many) and task targeting by group.
CREATE TABLE server_groups (
    id          BIGSERIAL PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL DEFAULT '',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE server_group_members (
    group_id  BIGINT NOT NULL REFERENCES server_groups(id) ON DELETE CASCADE,
    server_id BIGINT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, server_id)
);
CREATE INDEX server_group_members_server_idx ON server_group_members (server_id);

-- A task applies to a server if both lists are empty (= all servers), the
-- server is listed in server_ids, or it is a member of a group in group_ids.
ALTER TABLE tasks ADD COLUMN group_ids BIGINT[] NOT NULL DEFAULT '{}';
