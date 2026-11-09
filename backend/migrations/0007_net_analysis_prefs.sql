-- Per-server settings of the Network Analysis page: capture filter (BPF /
-- tshark capture filter), interface and preferred capture tool. A missing
-- row = defaults (empty filter and interface, tool "auto").
CREATE TABLE net_analysis_prefs (
    server_id   BIGINT PRIMARY KEY REFERENCES servers(id) ON DELETE CASCADE,
    filter      TEXT NOT NULL DEFAULT '',
    interface   TEXT NOT NULL DEFAULT '',
    tool        TEXT NOT NULL DEFAULT 'auto',
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
