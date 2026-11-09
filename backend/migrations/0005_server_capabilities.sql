-- Capabilities of a server (linux, bsd, nginx, lvm, …): set when adding /
-- editing the server (manually or probed) and updated by every OS information
-- run. NULL = not known yet.
ALTER TABLE servers ADD COLUMN capabilities TEXT[];
UPDATE servers s SET capabilities = (
    SELECT ARRAY(SELECT jsonb_array_elements_text(r.data->'capabilities')) FROM results r
     WHERE r.server_id = s.id AND r.kind = 'os_info' AND jsonb_typeof(r.data->'capabilities') = 'array'
     ORDER BY r.collected_at DESC LIMIT 1);
