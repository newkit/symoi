-- Indexes for the status evaluation (db::servers_status): the newest row per
-- (server, kind) / (server, custom task) and the last successful contact are
-- single index lookups, so the status page stays fast however much history
-- the retention period keeps (before: a sort of the whole history per server).
CREATE INDEX IF NOT EXISTS task_runs_server_kind_idx ON task_runs (server_id, kind, started_at DESC);
CREATE INDEX IF NOT EXISTS task_runs_server_success_idx ON task_runs (server_id, finished_at DESC) WHERE status = 'success';
CREATE INDEX IF NOT EXISTS results_custom_task_idx ON results (server_id, task_id, collected_at DESC) WHERE kind = 'custom';
