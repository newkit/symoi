//! MAC address history: the sightings of the `mac_table` task (forwarding
//! table and ARP table of a device) with first / last seen, the MAC trace
//! (where is this MAC / IP?) and the history of one device.

use crate::kinds::MacTableData;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use std::collections::{BTreeMap, BTreeSet};

/// At most this many MAC addresses per trace answer.
pub const TRACE_LIMIT: usize = 50;
/// At most this many rows in a device's history.
pub const HISTORY_LIMIT: i64 = 5000;

/// Store the sightings of one mac_table result (`at` = its collected_at, so
/// "current" = last_seen equals the device's latest successful run).
pub async fn record(pool: &PgPool, server_id: i64, at: DateTime<Utc>, data: &Value) -> sqlx::Result<()> {
    let Ok(d) = serde_json::from_value::<MacTableData>(data.clone()) else { return Ok(()) };
    if !d.available {
        return Ok(());
    }
    // one row per key (ON CONFLICT must not hit a row twice in one statement)
    let rows: BTreeMap<(String, String, i32), Option<i32>> = d
        .entries
        .iter()
        .map(|e| ((e.mac.clone(), e.port.clone(), e.vlan.map_or(0, |v| v as i32)), e.if_index.and_then(|i| i32::try_from(i).ok())))
        .collect();
    let (mut macs, mut ports, mut vlans, mut ifs) = (vec![], vec![], vec![], vec![]);
    for ((mac, port, vlan), ifi) in rows {
        macs.push(mac);
        ports.push(port);
        vlans.push(vlan);
        ifs.push(ifi);
    }
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO mac_sightings (mac, server_id, port, if_index, vlan, first_seen, last_seen)
         SELECT m, $1, p, i, v, $2, $2 FROM UNNEST($3::text[], $4::text[], $5::int[], $6::int[]) AS t(m, p, i, v)
         ON CONFLICT (mac, server_id, port, vlan) DO UPDATE SET last_seen = EXCLUDED.last_seen, if_index = EXCLUDED.if_index",
    )
    .bind(server_id)
    .bind(at)
    .bind(&macs)
    .bind(&ports)
    .bind(&ifs)
    .bind(&vlans)
    .execute(&mut *tx)
    .await?;
    let arp: BTreeSet<(String, String)> = d.arp.iter().map(|a| (a.mac.clone(), a.ip.clone())).collect();
    let (amacs, aips): (Vec<String>, Vec<String>) = arp.into_iter().unzip();
    sqlx::query(
        "INSERT INTO mac_ips (mac, ip, server_id, first_seen, last_seen)
         SELECT m, ip, $1, $2, $2 FROM UNNEST($3::text[], $4::text[]) AS t(m, ip)
         ON CONFLICT (mac, ip, server_id) DO UPDATE SET last_seen = EXCLUDED.last_seen",
    )
    .bind(server_id)
    .bind(at)
    .bind(&amacs)
    .bind(&aips)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// What a trace searches for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceQuery {
    /// a complete MAC address (aa:bb:cc:dd:ee:ff)
    Mac(String),
    /// 4–11 hex digits of a MAC address, separators ignored
    MacPart(String),
    /// an IPv4 address (via the ARP tables)
    Ip(String),
}

impl TraceQuery {
    /// Accepts aa:bb:cc:dd:ee:ff, aa-bb-…, aabb.ccdd.eeff, aabbccddeeff, a part
    /// of at least 4 hex digits, or an IPv4 address.
    pub fn parse(q: &str) -> Result<Self, String> {
        let q = q.trim();
        if q.is_empty() {
            return Err("enter a MAC address (or a part of it) or an IP address".into());
        }
        if let Ok(ip) = q.parse::<std::net::Ipv4Addr>() {
            return Ok(Self::Ip(ip.to_string()));
        }
        if q.len() > 32 {
            return Err("the search is too long".into());
        }
        let hex: String = q.chars().filter(|c| !matches!(c, ':' | '-' | '.' | ' ')).collect::<String>().to_ascii_lowercase();
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("not a MAC address or IPv4 address".into());
        }
        match hex.len() {
            12 => Ok(Self::Mac(hex.as_bytes().chunks(2).map(|c| std::str::from_utf8(c).unwrap_or_default()).collect::<Vec<_>>().join(":"))),
            4..=11 => Ok(Self::MacPart(hex)),
            n if n < 4 => Err("enter at least 4 hex digits of the MAC address".into()),
            _ => Err("a MAC address has 12 hex digits".into()),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Mac(_) => "mac",
            Self::MacPart(_) => "mac_part",
            Self::Ip(_) => "ip",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, sqlx::FromRow)]
pub struct Sighting {
    #[serde(skip)]
    pub mac: String,
    pub server_id: i64,
    pub server_name: String,
    pub port: String,
    pub if_index: Option<i32>,
    /// None = unknown (BRIDGE-MIB)
    pub vlan: Option<i32>,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    /// seen by the device's latest successful MAC table run
    pub current: bool,
    /// MAC addresses currently on this port (many = uplink / trunk)
    pub port_macs: i64,
    /// most likely the port the host is connected to (current, fewest MACs)
    #[sqlx(default)]
    pub access: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, sqlx::FromRow)]
pub struct IpSighting {
    #[serde(skip)]
    pub mac: String,
    pub ip: String,
    pub server_id: i64,
    pub server_name: String,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
}

/// A MAC address that belongs to an interface of a Symoi device (SNMP task).
#[derive(Debug, Clone, Serialize, PartialEq, sqlx::FromRow)]
pub struct Owner {
    #[serde(skip)]
    pub mac: String,
    pub server_id: i64,
    pub server_name: String,
    pub interface: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TracedMac {
    pub mac: String,
    pub last_seen: Option<DateTime<Utc>>,
    pub owners: Vec<Owner>,
    pub ips: Vec<IpSighting>,
    pub sightings: Vec<Sighting>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TraceResult {
    pub query: String,
    pub kind: &'static str,
    /// more MAC addresses matched than returned
    pub truncated: bool,
    pub macs: Vec<TracedMac>,
}

/// Latest successful mac_table run per device.
const LATEST: &str = "SELECT server_id, max(collected_at) AS at FROM results
                      WHERE kind = 'mac_table' AND (data->>'available')::boolean GROUP BY server_id";

/// Mark the likely access port(s) among the current sightings of one MAC:
/// the ports with the fewest MAC addresses (uplinks carry many).
pub fn mark_access(sightings: &mut [Sighting]) {
    let min = sightings.iter().filter(|s| s.current).map(|s| s.port_macs).min();
    for s in sightings.iter_mut() {
        s.access = s.current && Some(s.port_macs) == min;
    }
}

pub async fn trace(pool: &PgPool, q: &TraceQuery) -> sqlx::Result<TraceResult> {
    let limit = TRACE_LIMIT as i64 + 1;
    let mut macs: Vec<String> = match q {
        TraceQuery::Mac(m) => vec![m.clone()],
        TraceQuery::MacPart(p) => {
            sqlx::query_scalar(
                "SELECT mac FROM (SELECT mac FROM mac_sightings UNION SELECT mac FROM mac_ips) x
                 WHERE replace(mac, ':', '') LIKE '%' || $1 || '%' ORDER BY mac LIMIT $2",
            )
            .bind(p)
            .bind(limit)
            .fetch_all(pool)
            .await?
        }
        TraceQuery::Ip(ip) => {
            sqlx::query_scalar("SELECT mac FROM mac_ips WHERE ip = $1 GROUP BY mac ORDER BY max(last_seen) DESC LIMIT $2")
                .bind(ip)
                .bind(limit)
                .fetch_all(pool)
                .await?
        }
    };
    let truncated = macs.len() > TRACE_LIMIT;
    macs.truncate(TRACE_LIMIT);

    let sightings: Vec<Sighting> = sqlx::query_as(&format!(
        "WITH latest AS ({LATEST})
         SELECT ms.mac, ms.server_id, s.name AS server_name, ms.port, ms.if_index, NULLIF(ms.vlan, 0) AS vlan,
                ms.first_seen, ms.last_seen, COALESCE(ms.last_seen = l.at, false) AS current,
                (SELECT count(DISTINCT x.mac) FROM mac_sightings x
                  WHERE x.server_id = ms.server_id AND x.port = ms.port AND x.last_seen = l.at) AS port_macs
         FROM mac_sightings ms JOIN servers s ON s.id = ms.server_id LEFT JOIN latest l ON l.server_id = ms.server_id
         WHERE ms.mac = ANY($1)
         ORDER BY ms.mac, current DESC, ms.last_seen DESC, s.name, ms.port"
    ))
    .bind(&macs)
    .fetch_all(pool)
    .await?;
    let ips: Vec<IpSighting> = sqlx::query_as(
        "SELECT m.mac, m.ip, m.server_id, s.name AS server_name, m.first_seen, m.last_seen
         FROM mac_ips m JOIN servers s ON s.id = m.server_id WHERE m.mac = ANY($1) ORDER BY m.last_seen DESC, m.ip",
    )
    .bind(&macs)
    .fetch_all(pool)
    .await?;
    let owners: Vec<Owner> = sqlx::query_as(
        "SELECT i->>'mac' AS mac, r.server_id, s.name AS server_name, COALESCE(i->>'name', '') AS interface
         FROM (SELECT DISTINCT ON (server_id) server_id, data FROM results WHERE kind = 'snmp'
               ORDER BY server_id, collected_at DESC) r
         JOIN servers s ON s.id = r.server_id
         CROSS JOIN LATERAL jsonb_array_elements(COALESCE(r.data->'interfaces', '[]'::jsonb)) i
         WHERE i->>'mac' = ANY($1) ORDER BY s.name, interface",
    )
    .bind(&macs)
    .fetch_all(pool)
    .await?;

    let mut out: Vec<TracedMac> = macs
        .iter()
        .map(|m| {
            let mut sightings: Vec<Sighting> = sightings.iter().filter(|s| &s.mac == m).cloned().collect();
            mark_access(&mut sightings);
            // the likely access port first, then current, then newest
            sightings.sort_by(|a, b| (!a.access, !a.current, std::cmp::Reverse(a.last_seen)).cmp(&(!b.access, !b.current, std::cmp::Reverse(b.last_seen))));
            let ips: Vec<IpSighting> = ips.iter().filter(|s| &s.mac == m).cloned().collect();
            let last_seen = sightings.iter().map(|s| s.last_seen).chain(ips.iter().map(|s| s.last_seen)).max();
            TracedMac { mac: m.clone(), last_seen, owners: owners.iter().filter(|o| &o.mac == m).cloned().collect(), ips, sightings }
        })
        .filter(|t| matches!(q, TraceQuery::Mac(_)) || t.last_seen.is_some() || !t.owners.is_empty())
        .collect();
    out.sort_by(|a, b| b.last_seen.cmp(&a.last_seen).then_with(|| a.mac.cmp(&b.mac)));
    Ok(TraceResult { query: match q { TraceQuery::Mac(s) | TraceQuery::MacPart(s) | TraceQuery::Ip(s) => s.clone() }, kind: q.kind(), truncated, macs: out })
}

/// One row of a device's MAC history.
#[derive(Debug, Clone, Serialize, PartialEq, sqlx::FromRow)]
pub struct HistoryRow {
    pub mac: String,
    pub port: String,
    pub if_index: Option<i32>,
    pub vlan: Option<i32>,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub current: bool,
    /// IP addresses of this MAC (ARP tables of all devices)
    pub ips: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct History {
    /// collected_at of the latest successful MAC table run (None = never)
    pub collected_at: Option<DateTime<Utc>>,
    pub truncated: bool,
    pub rows: Vec<HistoryRow>,
}

/// Every MAC address a device has seen (current ones first), newest first.
pub async fn history(pool: &PgPool, server_id: i64) -> sqlx::Result<History> {
    let collected_at: Option<DateTime<Utc>> =
        sqlx::query_scalar(&format!("SELECT at FROM ({LATEST}) l WHERE server_id = $1")).bind(server_id).fetch_optional(pool).await?;
    let mut rows: Vec<HistoryRow> = sqlx::query_as(
        "SELECT ms.mac, ms.port, ms.if_index, NULLIF(ms.vlan, 0) AS vlan, ms.first_seen, ms.last_seen,
                COALESCE(ms.last_seen = $2, false) AS current,
                COALESCE((SELECT array_agg(DISTINCT ip ORDER BY ip) FROM mac_ips WHERE mac_ips.mac = ms.mac), '{}') AS ips
         FROM mac_sightings ms WHERE ms.server_id = $1
         ORDER BY current DESC, ms.last_seen DESC, ms.if_index NULLS LAST, ms.port, ms.mac LIMIT $3",
    )
    .bind(server_id)
    .bind(collected_at)
    .bind(HISTORY_LIMIT + 1)
    .fetch_all(pool)
    .await?;
    let truncated = rows.len() as i64 > HISTORY_LIMIT;
    rows.truncate(HISTORY_LIMIT as usize);
    Ok(History { collected_at, truncated, rows })
}

/// Retention: sightings not seen for `days` days.
pub async fn cleanup(pool: &PgPool, days: i32) -> sqlx::Result<u64> {
    let a = sqlx::query("DELETE FROM mac_sightings WHERE last_seen < now() - make_interval(days => $1::int)").bind(days).execute(pool).await?;
    let b = sqlx::query("DELETE FROM mac_ips WHERE last_seen < now() - make_interval(days => $1::int)").bind(days).execute(pool).await?;
    Ok(a.rows_affected() + b.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_queries() {
        let mac = |s: &str| TraceQuery::Mac(s.into());
        for q in ["AA:BB:CC:00:11:22", "aa-bb-cc-00-11-22", "aabb.cc00.1122", "aabbcc001122", " aa bb cc 00 11 22 "] {
            assert_eq!(TraceQuery::parse(q), Ok(mac("aa:bb:cc:00:11:22")), "{q}");
        }
        assert_eq!(TraceQuery::parse("cc:00:11"), Ok(TraceQuery::MacPart("cc0011".into())));
        assert_eq!(TraceQuery::parse("10.1.2.3"), Ok(TraceQuery::Ip("10.1.2.3".into())));
        assert_eq!(TraceQuery::parse("10.1.2.3").unwrap().kind(), "ip");
        for bad in ["", "ab", "zz:zz:zz:zz:zz:zz", "aabbccddeeff00", "host.example", "' OR 1=1 --"] {
            assert!(TraceQuery::parse(bad).is_err(), "{bad}");
        }
    }

    fn s(port: &str, current: bool, port_macs: i64) -> Sighting {
        let t = Utc::now();
        Sighting { mac: "m".into(), server_id: 1, server_name: "sw".into(), port: port.into(), if_index: None, vlan: None,
                   first_seen: t, last_seen: t, current, port_macs, access: false }
    }

    #[test]
    fn access_port_is_the_current_one_with_fewest_macs() {
        let mut v = vec![s("Eth1/49", true, 120), s("Eth1/5", true, 1), s("Eth1/7", false, 0), s("Eth1/48", true, 1)];
        mark_access(&mut v);
        assert_eq!(v.iter().map(|x| x.access).collect::<Vec<_>>(), [false, true, false, true]);
        let mut gone = vec![s("Eth1/5", false, 0)];
        mark_access(&mut gone);
        assert!(!gone[0].access, "nothing current, no access port");
    }
}
