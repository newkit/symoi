-- Devices (SPECIFICATION 12.4): servers and switches share the servers table.
-- device_type: 'server' (Linux / BSD over SSH) or 'switch' (SNMP, later CLI).
-- platform:    driver hint for switches ('' = detect, fs_fsos, lenovo_cnos, lenovo_enos, generic).
-- snmp:        SNMP access (NULL = off): version, port, community / v3 user and secrets.
ALTER TABLE servers ADD COLUMN device_type TEXT NOT NULL DEFAULT 'server' CHECK (device_type IN ('server', 'switch'));
ALTER TABLE servers ADD COLUMN platform TEXT NOT NULL DEFAULT '';
ALTER TABLE servers ADD COLUMN snmp JSONB;
