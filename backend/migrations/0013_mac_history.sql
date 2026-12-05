-- MAC address history (MAC trace): every MAC address a device's forwarding
-- table showed on a port / VLAN, and every IP ↔ MAC pair of its ARP table,
-- with first and last sighting. Written after each mac_table run; last_seen
-- equals the collected_at of the run that saw it last. Retention as results.
CREATE TABLE mac_sightings (
    id          BIGSERIAL PRIMARY KEY,
    mac         TEXT NOT NULL,                 -- aa:bb:cc:dd:ee:ff
    server_id   BIGINT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    port        TEXT NOT NULL,                 -- ifName, else "port N"
    if_index    INT,
    vlan        INT NOT NULL DEFAULT 0,        -- 0 = unknown (BRIDGE-MIB)
    first_seen  TIMESTAMPTZ NOT NULL,
    last_seen   TIMESTAMPTZ NOT NULL,
    UNIQUE (mac, server_id, port, vlan)
);
CREATE INDEX mac_sightings_server ON mac_sightings (server_id, last_seen);
CREATE INDEX mac_sightings_last_seen ON mac_sightings (last_seen);

CREATE TABLE mac_ips (
    mac         TEXT NOT NULL,
    ip          TEXT NOT NULL,
    server_id   BIGINT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    first_seen  TIMESTAMPTZ NOT NULL,
    last_seen   TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (mac, ip, server_id)
);
CREATE INDEX mac_ips_ip ON mac_ips (ip);
CREATE INDEX mac_ips_last_seen ON mac_ips (last_seen);
