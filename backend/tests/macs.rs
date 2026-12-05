//! MAC history and MAC trace against a throw-away database
//! (TEST_DATABASE_URL, see tests/common).

mod common;

use axum::http::StatusCode;
use chrono::{Duration, Utc};
use common::{call, setup};
use serde_json::{json, Value};

/// Stores one mac_table result like the executor does.
async fn mac_run(pool: &sqlx::PgPool, server_id: i64, at: chrono::DateTime<Utc>, entries: &[(&str, u32, &str)], arp: &[(&str, &str)]) {
    let data = json!({
        "available": true, "error": null, "version": "2c", "source": "q-bridge",
        "entries": entries.iter().map(|(mac, vlan, port)| json!({"mac": mac, "vlan": vlan, "bridge_port": 1, "if_index": 1, "port": port, "status": "learned"})).collect::<Vec<_>>(),
        "arp": arp.iter().map(|(ip, mac)| json!({"ip": ip, "mac": mac, "if_index": 100})).collect::<Vec<_>>(),
    });
    sqlx::query("INSERT INTO results (server_id, kind, data, collected_at) VALUES ($1, 'mac_table', $2, $3)")
        .bind(server_id)
        .bind(&data)
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
    symoi::macs::record(pool, server_id, at, &data).await.unwrap();
}

async fn switch(app: &axum::Router, name: &str) -> i64 {
    let (s, v) = call(app, "POST", "/api/servers", Some(json!({"name": name, "hostname": "192.0.2.20", "device_type": "switch",
        "enabled": false, "snmp": {"enabled": true, "community": "ro"}}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["id"].as_i64().unwrap()
}

/// One test: every test wipes the shared database schema.
#[tokio::test]
async fn mac_history_and_trace() {
    let Some((app, pool, _)) = setup().await else { return };
    let core = switch(&app, "sw-core").await;
    let access = switch(&app, "sw-access").await;
    let (t1, t2) = (Utc::now() - Duration::hours(2), Utc::now() - Duration::hours(1));
    let host = "02:aa:00:00:00:01";

    // run 1: the host on sw-access Eth1/5; the core sees it behind its uplink (3 MACs)
    mac_run(&pool, access, t1, &[(host, 10, "Eth1/5"), ("02:aa:00:00:00:02", 10, "Eth1/6")], &[]).await;
    mac_run(&pool, core, t1, &[(host, 10, "Eth1/49"), ("02:aa:00:00:00:02", 10, "Eth1/49"), ("02:bb:00:00:00:09", 10, "Eth1/49")],
            &[("10.0.10.21", host)]).await;
    // run 2: the host moved to Eth1/7 on sw-access; a failed run does not change "current"
    mac_run(&pool, access, t2, &[(host, 10, "Eth1/7"), ("02:aa:00:00:00:02", 10, "Eth1/6")], &[]).await;
    sqlx::query("INSERT INTO results (server_id, kind, data) VALUES ($1, 'mac_table', $2)")
        .bind(core)
        .bind(json!({"available": false, "error": "no SNMP response", "entries": [], "arp": []}))
        .execute(&pool)
        .await
        .unwrap();
    // the SNMP task knows the core switch's own interface MACs
    sqlx::query("INSERT INTO results (server_id, kind, data) VALUES ($1, 'snmp', $2)")
        .bind(core)
        .bind(json!({"available": true, "interfaces": [{"index": 49, "name": "Eth1/49", "mac": "02:bb:00:00:00:09"}]}))
        .execute(&pool)
        .await
        .unwrap();

    // ---- trace by MAC (any notation) ----
    let (s, v) = call(&app, "GET", "/api/mac-trace?q=02-AA-00-00-00-01", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((v["kind"].as_str(), v["query"].as_str(), v["truncated"].as_bool()), (Some("mac"), Some(host), Some(false)));
    let m = &v["macs"][0];
    assert_eq!(m["mac"], host);
    let rows: Vec<(String, String, bool, bool, i64)> = m["sightings"].as_array().unwrap().iter()
        .map(|x| (x["server_name"].as_str().unwrap().into(), x["port"].as_str().unwrap().into(), x["current"].as_bool().unwrap(),
                  x["access"].as_bool().unwrap(), x["port_macs"].as_i64().unwrap()))
        .collect();
    assert_eq!(rows, [
        ("sw-access".into(), "Eth1/7".into(), true, true, 1),   // where the host is now (fewest MACs on the port)
        ("sw-core".into(), "Eth1/49".into(), true, false, 3),   // latest successful core run (t1): uplink with 3 MACs
        ("sw-access".into(), "Eth1/5".into(), false, false, 0), // where it was
    ], "{m}");
    let moved = m["sightings"].as_array().unwrap().iter().find(|x| x["port"] == "Eth1/5").unwrap();
    assert_eq!(moved["vlan"], 10);
    assert!(moved["first_seen"].as_str().unwrap() == moved["last_seen"].as_str().unwrap(), "seen once: {moved}");
    assert_eq!(m["ips"][0]["ip"], "10.0.10.21");
    assert_eq!(m["ips"][0]["server_name"], "sw-core");

    // ---- by IP, by part, owner ----
    let (_, v) = call(&app, "GET", "/api/mac-trace?q=10.0.10.21", None).await;
    assert_eq!((v["kind"].as_str(), v["macs"].as_array().unwrap().len(), v["macs"][0]["mac"].as_str()), (Some("ip"), 1, Some(host)));
    let (_, v) = call(&app, "GET", "/api/mac-trace?q=aa:00:00", None).await;
    let found: Vec<&str> = v["macs"].as_array().unwrap().iter().map(|m| m["mac"].as_str().unwrap()).collect();
    assert_eq!(v["kind"], "mac_part");
    assert!(found.len() == 2 && found.contains(&host) && found.contains(&"02:aa:00:00:00:02"), "{v}");
    let (_, v) = call(&app, "GET", "/api/mac-trace?q=02bb.0000.0009", None).await;
    assert_eq!(v["macs"][0]["owners"], json!([{"server_id": core, "server_name": "sw-core", "interface": "Eth1/49"}]), "{v}");
    let (_, v) = call(&app, "GET", "/api/mac-trace?q=02:cc:00:00:00:01", None).await;
    assert_eq!((v["macs"][0]["sightings"].as_array().map(Vec::len), v["macs"][0]["last_seen"].clone()), (Some(0), Value::Null), "unknown MAC: {v}");
    for bad in ["", "ab", "nonsense", "aabbccddeeff00"] {
        let (s, v) = call(&app, "GET", &format!("/api/mac-trace?q={bad}"), None).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }

    // ---- history of one device ----
    let (s, h) = call(&app, "GET", &format!("/api/servers/{access}/mac-history"), None).await;
    assert_eq!(s, StatusCode::OK, "{h}");
    assert_eq!(h["truncated"], false);
    let rows: Vec<(&str, &str, bool)> = h["rows"].as_array().unwrap().iter()
        .map(|r| (r["mac"].as_str().unwrap(), r["port"].as_str().unwrap(), r["current"].as_bool().unwrap()))
        .collect();
    assert_eq!(rows, [("02:aa:00:00:00:02", "Eth1/6", true), ("02:aa:00:00:00:01", "Eth1/7", true), ("02:aa:00:00:00:01", "Eth1/5", false)], "current first, by port: {h}");
    let stays = h["rows"].as_array().unwrap().iter().find(|r| r["port"] == "Eth1/6").unwrap();
    assert!(stays["first_seen"].as_str().unwrap() < stays["last_seen"].as_str().unwrap(), "seen twice: {stays}");
    assert_eq!(h["rows"][1]["ips"], json!(["10.0.10.21"]), "IPs from any device's ARP table");
    let (s, _) = call(&app, "GET", "/api/servers/99999/mac-history", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // ---- retention and deletion ----
    sqlx::query("UPDATE mac_sightings SET last_seen = now() - interval '400 days' WHERE port = 'Eth1/5'").execute(&pool).await.unwrap();
    assert_eq!(symoi::macs::cleanup(&pool, 365).await.unwrap(), 1);
    let (s, _) = call(&app, "DELETE", &format!("/api/servers/{core}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM mac_ips").fetch_one(&pool).await.unwrap();
    assert_eq!(n, 0, "deleted with the device");
}
