//! Devices (servers and switches) with SNMP access, the global SNMP default
//! and their config export, against a throw-away database (TEST_DATABASE_URL,
//! see tests/common).

mod common;

use axum::http::StatusCode;
use common::{call, setup};
use serde_json::{json, Value};

/// One test: every test wipes the shared database schema.
#[tokio::test]
async fn devices_and_snmp() {
    let Some((app, pool, _)) = setup().await else { return };

    // ---- a switch needs SSH, SNMP or both ----
    let sw = json!({"name": "sw-core-01", "hostname": "192.0.2.10", "device_type": "switch", "platform": "fs_fsos"});
    let (s, v) = call(&app, "POST", "/api/servers", Some(sw.clone())).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["error"].as_str().unwrap().contains("SNMP access or both"), "{v}");
    let mut with_snmp = sw.clone();
    with_snmp["snmp"] = json!({"enabled": true, "version": "2c", "community": "fs-ro-secret"});
    let (s, v) = call(&app, "POST", "/api/servers", Some(with_snmp)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["id"].as_i64().unwrap();
    assert_eq!((v["device_type"].as_str(), v["platform"].as_str(), v["username"].as_str()), (Some("switch"), Some("fs_fsos"), Some("")));
    assert_eq!(v["capabilities"], json!(["switch", "snmp"]), "{v}");
    assert_eq!(v["snmp"]["version"], "2c");
    assert_eq!(v["snmp"]["port"], 161);
    assert_eq!(v["snmp"]["community_set"], true);
    let (_, list) = call(&app, "GET", "/api/servers", None).await;
    assert!(!list.to_string().contains("fs-ro-secret"), "secrets never returned");

    // invalid input
    for bad in [
        json!({"device_type": "router"}),
        json!({"platform": "cisco_ios"}),
        json!({"snmp": {"enabled": true, "community": "has space"}}),
        json!({"snmp": {"enabled": true, "version": "3", "user": "mon", "auth_password": "short"}}),
        json!({"snmp": {"enabled": false}}),
    ] {
        let mut b = sw.clone();
        b.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        let (s, v) = call(&app, "PUT", &format!("/api/servers/{id}"), Some(b.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{b} → {v}");
    }
    // ---- SSH only, SSH + SNMP, neither ----
    let ssh_sw = json!({"name": "sw-ssh", "hostname": "192.0.2.11", "device_type": "switch", "username": "admin", "password": "sw-pw"});
    let (s, v) = call(&app, "POST", "/api/servers", Some(ssh_sw.clone())).await;
    assert_eq!(s, StatusCode::CREATED, "a switch with SSH only: {v}");
    let ssh_id = v["id"].as_i64().unwrap();
    assert_eq!((v["capabilities"].clone(), v["snmp"].clone()), (json!(["switch", "ssh"]), Value::Null), "{v}");
    let (s, v) = call(&app, "POST", &format!("/api/servers/{ssh_id}/run"), None).await;
    assert_eq!((s, v["queued"].as_i64()), (StatusCode::OK, Some(2)), "SSH only: mac_table (CLI) and net_info: {v}");
    let (s, v) = call(&app, "POST", "/api/servers", Some(json!({"name": "sw-nopw", "hostname": "192.0.2.12", "device_type": "switch", "username": "admin"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "SSH with password auth needs a password: {v}");
    let mut both = ssh_sw.clone();
    both["snmp"] = json!({"enabled": true, "community": "both-ro"});
    let (s, v) = call(&app, "PUT", &format!("/api/servers/{ssh_id}"), Some(both)).await;
    assert_eq!((s, v["capabilities"].clone()), (StatusCode::OK, json!(["switch", "snmp", "ssh"])), "{v}");
    assert_eq!(v["has_password"], true, "the stored password is kept");
    let (s, v) = call(&app, "GET", &format!("/api/console/{ssh_id}"), None).await;
    assert_eq!((s, v["switch"].as_bool(), v["target"].as_str()), (StatusCode::OK, Some(true), Some("admin@192.0.2.11:22")), "{v}");
    // SSH off again (empty user): SNMP only
    let mut snmp_only = ssh_sw.clone();
    snmp_only["username"] = json!("");
    let (s, v) = call(&app, "PUT", &format!("/api/servers/{ssh_id}"), Some(snmp_only.clone())).await;
    assert_eq!((s, v["capabilities"].clone()), (StatusCode::OK, json!(["switch", "snmp"])), "{v}");
    let (s, v) = call(&app, "GET", &format!("/api/console/{ssh_id}"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "no console without SSH: {v}");
    snmp_only["snmp"] = json!({"enabled": false});
    let (s, v) = call(&app, "PUT", &format!("/api/servers/{ssh_id}"), Some(snmp_only)).await;
    assert!(s == StatusCode::BAD_REQUEST && v["error"].as_str().unwrap().contains("SSH access"), "neither: {v}");
    let (s, _) = call(&app, "DELETE", &format!("/api/servers/{ssh_id}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    let (s, v) = call(&app, "POST", "/api/servers", Some(json!({"name": "srv", "hostname": "h1", "password": "pw"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "servers still need a user: {v}");

    // omitted snmp = unchanged; "" removes the community (global default); v3
    let (s, v) = call(&app, "PUT", &format!("/api/servers/{id}"), Some(sw.clone())).await;
    assert_eq!((s, v["snmp"]["community_set"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
    let mut b = sw.clone();
    b["snmp"] = json!({"enabled": true, "community": "", "port": 1161});
    let (_, v) = call(&app, "PUT", &format!("/api/servers/{id}"), Some(b)).await;
    assert_eq!((v["snmp"]["community_set"].as_bool(), v["snmp"]["port"].as_i64()), (Some(false), Some(1161)), "{v}");
    let mut b = sw.clone();
    b["snmp"] = json!({"enabled": true, "version": "3", "user": "monitor", "level": "authPriv", "auth_protocol": "SHA-256",
                       "auth_password": "auth-secret-1", "priv_protocol": "AES-256", "priv_password": "priv-secret-1"});
    let (s, v) = call(&app, "PUT", &format!("/api/servers/{id}"), Some(b)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((v["snmp"]["user"].as_str(), v["snmp"]["auth_password_set"].as_bool(), v["snmp"]["priv_password_set"].as_bool()), (Some("monitor"), Some(true), Some(true)));
    assert!(!v.to_string().contains("secret-1"));

    // ---- only SNMP tasks run on a switch ----
    let (s, v) = call(&app, "POST", &format!("/api/servers/{id}/run"), None).await;
    assert_eq!((s, v["queued"].as_i64()), (StatusCode::OK, Some(2)), "only the SNMP tasks (snmp, mac_table): {v}");
    let (_, tasks) = call(&app, "GET", "/api/tasks", None).await;
    let task = |k: &str| tasks.as_array().unwrap().iter().find(|t| t["kind"] == k).unwrap().clone();
    assert_eq!((task("snmp")["periodic"].as_bool(), task("snmp")["interval_seconds"].as_i64()), (Some(true), Some(300)));
    let (s, v) = call(&app, "POST", &format!("/api/tasks/{}/run", task("cpu")["id"]), Some(json!({"server_id": id}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "no CPU task on a switch: {v}");

    // ---- a server with SNMP in addition ----
    let (s, v) = call(&app, "POST", "/api/servers", Some(json!({"name": "web01", "hostname": "web01.invalid", "username": "root",
        "password": "pw", "capabilities": ["linux", "snmp", "switch"], "snmp": {"enabled": true}}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["device_type"], "server");
    assert_eq!(v["capabilities"], json!(["linux", "snmp"]), "derived capabilities are not stored: {v}");
    let web_id = v["id"].as_i64().unwrap();
    let stored: Vec<String> = sqlx::query_scalar("SELECT capabilities FROM servers WHERE id = $1").bind(web_id).fetch_one(&pool).await.unwrap();
    assert_eq!(stored, vec!["linux"]);

    // ---- global default community: admins only, never returned ----
    let (s, v) = call(&app, "GET", "/api/settings/snmp", None).await;
    assert_eq!((s, v.clone()), (StatusCode::OK, json!({"community_set": false})));
    let (s, v) = call(&app, "PUT", "/api/settings/snmp", Some(json!({"community": "global-ro"}))).await;
    assert_eq!((s, v.clone()), (StatusCode::OK, json!({"community_set": true})), "{v}");
    let (s, _) = call(&app, "PUT", "/api/settings/snmp", Some(json!({"community": "bad\"quote"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, v) = call(&app, "PUT", "/api/settings/snmp", Some(json!({}))).await;
    assert_eq!(v, json!({"community_set": true}), "omitted = kept");
    let (_, general) = call(&app, "GET", "/api/settings", None).await;
    assert!(!general.to_string().contains("global-ro"), "not in the viewer-readable settings");

    // ---- config export / import ----
    let (_, exp) = call(&app, "GET", "/api/config/export?secrets=false", None).await;
    let e_sw = exp["servers"].as_array().unwrap().iter().find(|s| s["name"] == "sw-core-01").unwrap().clone();
    assert_eq!((e_sw["device_type"].as_str(), e_sw["platform"].as_str()), (Some("switch"), Some("fs_fsos")));
    assert_eq!(e_sw["snmp"]["user"], "monitor");
    assert_eq!(e_sw["snmp"]["auth_password"], Value::Null, "no secrets: {e_sw}");
    assert!(exp.get("snmp_default").is_none() && !exp.to_string().contains("secret-1"));
    let web = exp["servers"].as_array().unwrap().iter().find(|s| s["name"] == "web01").unwrap();
    assert_eq!(web["capabilities"], json!(["linux"]));
    let (_, full) = call(&app, "GET", "/api/config/export?secrets=true", None).await;
    assert_eq!(full["snmp_default"]["community"], "global-ro");
    assert!(full.to_string().contains("auth-secret-1"));
    // re-import without secrets keeps the stored ones; a new device is created
    let mut imp = exp.clone();
    let mut copy = e_sw.clone();
    copy["name"] = json!("sw-copy");
    imp["servers"].as_array_mut().unwrap().push(copy);
    let (s, r) = call(&app, "POST", "/api/config/import", Some(json!({"config": imp, "mode": "merge", "dry_run": false}))).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert!(r["warnings"].to_string().contains("device 'sw-copy': the SNMP settings lack their secrets"), "{r}");
    assert!(!r["warnings"].to_string().contains("'sw-copy' uses password authentication"), "no SSH, no password warning: {r}");
    let (_, list) = call(&app, "GET", "/api/servers", None).await;
    let get = |n: &str| list.as_array().unwrap().iter().find(|s| s["name"] == n).unwrap().clone();
    assert_eq!(get("sw-core-01")["snmp"]["auth_password_set"], true, "stored secrets kept");
    assert_eq!((get("sw-copy")["device_type"].as_str(), get("sw-copy")["snmp"]["auth_password_set"].as_bool()), (Some("switch"), Some(false)));
}
