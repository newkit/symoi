-- Explicit task targeting: "all servers" is a flag (instead of "both lists
-- empty"), servers can be excluded. A task applies to a server if
--   (all_servers OR server listed OR member of a listed group)
--   AND the server is not in excluded_server_ids.
-- No targets at all now means: runs nowhere.
ALTER TABLE tasks ADD COLUMN all_servers BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE tasks ADD COLUMN excluded_server_ids BIGINT[] NOT NULL DEFAULT '{}';
UPDATE tasks SET all_servers = true WHERE server_ids = '{}' AND group_ids = '{}';
