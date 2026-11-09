//! API integration test against a real PostgreSQL database.
//!
//! Set `TEST_DATABASE_URL` (a throw-away database – its schema is wiped!), e.g.
//!   TEST_DATABASE_URL=postgres://symo:symo@localhost:55433/symoai_test cargo test --test api
//! The test is skipped when the variable is not set.

use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{path::PathBuf, sync::Arc, time::Duration};
use symoai::{ansible::Runner, api, config::Config, db, executor::Executor, AppState};
use tower::ServiceExt;

async fn setup() -> Option<(Router, PgPool)> {
    let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL not set – skipping API test");
        return None;
    };
    let pool = PgPool::connect(&url).await.expect("connect test db");
    sqlx::query("DROP SCHEMA public CASCADE").execute(&pool).await.unwrap();
    sqlx::query("CREATE SCHEMA public").execute(&pool).await.unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    db::seed_default_tasks(&pool).await.unwrap();

    let playbook_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ansible/playbooks");
    let config = Config {
        database_url: url,
        bind_addr: "127.0.0.1:0".into(),
        playbook_dir: playbook_dir.clone(),
        static_dir: PathBuf::from("/nonexistent"),
        max_concurrent_runs: 2,
        run_timeout: Duration::from_secs(60),
        host_key_checking: false,
        ansible_playbook_bin: "ansible-playbook".into(),
    };
    let executor = Executor::new(pool.clone(), Runner::from_config(&config), 2);
    let state = AppState { pool: pool.clone(), config: Arc::new(config), executor };
    Some((api::router(state), pool))
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = match body {
        Some(b) => {
            req = req.header("content-type", "application/json");
            Body::from(b.to_string())
        }
        None => Body::empty(),
    };
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
    (status, v)
}

#[tokio::test]
async fn api_end_to_end() {
    let Some((app, pool)) = setup().await else { return };

    // ---- meta ----
    let (s, v) = call(&app, "GET", "/api/health", None).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::OK, Some("ok")));
    let (_, v) = call(&app, "GET", "/api/version", None).await;
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    let (s, v) = call(&app, "GET", "/api/nope", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(v["error"].is_string());
    let (_, kinds) = call(&app, "GET", "/api/task-kinds", None).await;
    assert_eq!(kinds.as_array().unwrap().len(), 10);
    let upg = kinds.as_array().unwrap().iter().find(|k| k["kind"] == "upgrade").unwrap();
    assert_eq!(upg["category"], "action");
    assert_eq!(upg["playbook"], "upgrade.yml");
    let net = kinds.as_array().unwrap().iter().find(|k| k["kind"] == "network").unwrap();
    assert_eq!(net["category"], "health");
    assert_eq!(net["playbook"], "network.yml");
    assert!(net["params"].as_array().unwrap().iter().any(|p| p["key"] == "target_host"));
    let (s, pb) = call(&app, "GET", "/api/task-kinds/network/playbook", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(pb["playbook"], "network.yml");
    assert!(pb["path"].as_str().unwrap().ends_with("ansible/playbooks/network.yml"));
    assert!(pb["content"].as_str().unwrap().contains("Check network connectivity"));
    assert_eq!(call(&app, "GET", "/api/task-kinds/bogus/playbook", None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "GET", "/api/task-kinds/..%2F..%2Fetc%2Fpasswd/playbook", None).await.0, StatusCode::NOT_FOUND);

    // ---- seeded tasks ----
    let (_, tasks) = call(&app, "GET", "/api/tasks", None).await;
    let tasks = tasks.as_array().unwrap().clone();
    assert_eq!(tasks.len(), 10);
    let upgrade_task = tasks.iter().find(|t| t["kind"] == "upgrade").unwrap().clone();
    assert_eq!(upgrade_task["periodic"], false, "server updates are not run periodically by default");
    assert_eq!(upgrade_task["parameters"]["reboot_if_required"], false);
    let cpu_task = tasks.iter().find(|t| t["kind"] == "cpu").unwrap();
    assert_eq!(cpu_task["periodic"], true);
    assert_eq!(cpu_task["interval_seconds"], Value::Null);
    assert_eq!(cpu_task["effective_interval_seconds"], 600);
    assert_eq!(tasks.iter().find(|t| t["kind"] == "packages").unwrap()["effective_interval_seconds"], 3600);

    // ---- settings ----
    let (_, st) = call(&app, "GET", "/api/settings", None).await;
    assert_eq!(st["default_interval_seconds"], 600);
    assert_eq!(st["mute_durations_seconds"], json!([300, 86400, 604800, 0]));
    let mut bad = st.clone();
    bad["mute_durations_seconds"] = json!([]);
    assert_eq!(call(&app, "PUT", "/api/settings", Some(bad)).await.0, StatusCode::BAD_REQUEST);
    let mut bad = st.clone();
    bad["disk_warn"] = json!(99);
    bad["disk_crit"] = json!(90);
    assert_eq!(call(&app, "PUT", "/api/settings", Some(bad)).await.0, StatusCode::BAD_REQUEST);
    let mut good = st.clone();
    good["default_interval_seconds"] = json!(300);
    let (s, v) = call(&app, "PUT", "/api/settings", Some(good)).await;
    assert_eq!((s, v["default_interval_seconds"].as_i64()), (StatusCode::OK, Some(300)));
    let (_, t) = call(&app, "GET", &format!("/api/tasks/{}", cpu_task["id"]), None).await;
    assert_eq!(t["effective_interval_seconds"], 300, "default interval applies to tasks without own interval");

    // ---- ssh keys ----
    let (s, key) =
        call(&app, "POST", "/api/ssh-keys/generate", Some(json!({"name": "deploy", "key_type": "ed25519"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{key}");
    assert!(key.get("private_key").is_none(), "private key must never be returned");
    assert_eq!(key["key_type"], "ssh-ed25519");
    assert_eq!(key["used_by"], 0);
    let (s, _) = call(&app, "POST", "/api/ssh-keys", Some(json!({"name": "junk", "private_key": "nope"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) =
        call(&app, "POST", "/api/ssh-keys/generate", Some(json!({"name": "deploy", "key_type": "ed25519"}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "duplicate name");

    // ---- servers ----
    let (s, v) = call(&app, "POST", "/api/servers",
        Some(json!({"name": "web1", "hostname": "web1.example", "username": "root", "auth_method": "password"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "password required: {v}");
    let (s, _) = call(&app, "POST", "/api/servers",
        Some(json!({"name": "x", "hostname": "-oProxyCommand=evil", "username": "root", "auth_method": "password", "password": "p"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "option injection via hostname rejected");
    let (s, web1) = call(&app, "POST", "/api/servers", Some(json!({
        "name": "web1", "hostname": "web1.example", "username": "admin", "auth_method": "password",
        "password": "s3cret", "use_become": true}))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(web1["has_password"], true);
    assert_eq!(web1["port"], 22);
    assert!(web1.get("password").is_none(), "password must never be returned");
    let (s, db1) = call(&app, "POST", "/api/servers", Some(json!({
        "name": "db1", "hostname": "db1.invalid", "port": 2222, "username": "admin",
        "auth_method": "key", "ssh_key_id": key["id"]}))).await;
    assert_eq!(s, StatusCode::CREATED, "{db1}");
    assert_eq!(db1["has_password"], false);

    let (s, _) = call(&app, "DELETE", &format!("/api/ssh-keys/{}", key["id"]), None).await;
    assert_eq!(s, StatusCode::CONFLICT, "key in use");
    let (_, keys) = call(&app, "GET", "/api/ssh-keys", None).await;
    assert_eq!(keys[0]["used_by"], 1);

    // edit without password keeps it
    let web1_id = web1["id"].as_i64().unwrap();
    let (s, v) = call(&app, "PUT", &format!("/api/servers/{web1_id}"), Some(json!({
        "name": "web1", "hostname": "web1.example.org", "username": "admin", "auth_method": "password",
        "password": "", "use_become": true, "description": "frontend"}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["hostname"], "web1.example.org");
    assert_eq!(v["has_password"], true);
    let (pw,): (Option<String>,) =
        sqlx::query_as("SELECT password FROM servers WHERE id = $1").bind(web1_id).fetch_one(&pool).await.unwrap();
    assert_eq!(pw.as_deref(), Some("s3cret"));

    // ---- tasks CRUD ----
    let (s, v) = call(&app, "POST", "/api/tasks", Some(json!({
        "name": "evil", "kind": "cpu", "parameters": {"ansible_ssh_common_args": "-oProxyCommand=x"}}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, _) = call(&app, "POST", "/api/tasks", Some(json!({"name": "fast", "kind": "cpu", "interval_seconds": 5}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, t) = call(&app, "POST", "/api/tasks", Some(json!({
        "name": "Ping gateway", "kind": "network", "parameters": {"target_host": "10.0.0.1", "check_port": "443"},
        "server_ids": [web1_id, web1_id]}))).await;
    assert_eq!(s, StatusCode::CREATED, "{t}");
    assert_eq!(t["periodic"], true, "periodic by default");
    assert_eq!(t["parameters"], json!({"target_host": "10.0.0.1", "ping_count": 3, "check_port": 443}));
    assert_eq!(t["server_ids"], json!([web1_id]));
    let tid = t["id"].as_i64().unwrap();
    let (s, t2) = call(&app, "PUT", &format!("/api/tasks/{tid}"), Some(json!({
        "name": "Ping gateway", "kind": "network", "parameters": {"target_host": "10.0.0.254"},
        "periodic": false, "interval_seconds": 120}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t2["periodic"], false);
    assert_eq!(t2["effective_interval_seconds"], 120);
    assert_eq!(t2["server_ids"], json!([]));
    assert_eq!(call(&app, "DELETE", &format!("/api/tasks/{tid}"), None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "GET", &format!("/api/tasks/{tid}"), None).await.0, StatusCode::NOT_FOUND);

    // ---- status ----
    let (_, all) = call(&app, "GET", "/api/status", None).await;
    assert!(all.as_array().unwrap().iter().all(|s| s["status"] == "unknown"), "never contacted => unknown");

    // simulate collected data for web1: a successful run + results
    let cpu_tid = cpu_task["id"].as_i64().unwrap();
    let insert_result = |kind: &'static str, data: Value| {
        let pool = pool.clone();
        async move {
            let (run_id,): (i64,) = sqlx::query_as(
                "INSERT INTO task_runs (task_id, server_id, kind, status, finished_at, duration_ms)
                 VALUES ($1, $2, $3, 'success', now(), 1) RETURNING id",
            )
            .bind(cpu_tid)
            .bind(web1_id)
            .bind(kind)
            .fetch_one(&pool)
            .await
            .unwrap();
            sqlx::query("INSERT INTO results (server_id, task_id, run_id, kind, data) VALUES ($1, $2, $3, $4, $5)")
                .bind(web1_id)
                .bind(cpu_tid)
                .bind(run_id)
                .bind(kind)
                .bind(data)
                .execute(&pool)
                .await
                .unwrap();
        }
    };
    insert_result("cpu", json!({"load1": 0.1, "load5": 0.2, "load15": 0.1, "cpu_count": 2, "running_procs": 1, "total_procs": 50})).await;
    let (_, st) = call(&app, "GET", &format!("/api/servers/{web1_id}/status"), None).await;
    assert_eq!(st["status"], "green", "{st}");
    assert_eq!(st["summary"]["cpu_load_per_core"], 0.1);
    assert!(st["last_contact"].is_string());

    insert_result("updates", json!({"pkg_mgr": "apt", "upgradable": [{"name": "openssl", "version": "3.0.13", "repo": "security"}], "removable": []})).await;
    let (_, st) = call(&app, "GET", &format!("/api/servers/{web1_id}/status"), None).await;
    assert_eq!(st["status"], "yellow");
    assert_eq!(st["summary"]["upgradable_count"], 1);

    insert_result("cpu", json!({"load1": 9.0, "load5": 9.0, "load15": 9.0, "cpu_count": 2, "running_procs": 9, "total_procs": 50})).await;
    let (_, st) = call(&app, "GET", &format!("/api/servers/{web1_id}/status"), None).await;
    assert_eq!(st["status"], "red");
    assert_eq!(st["issues"][0]["severity"], "critical");
    assert_eq!(st["latest"]["cpu"]["data"]["load5"], 9.0);

    insert_result("packages", json!({"count": 2, "packages": [{"name": "a", "version": "1", "arch": "x"}, {"name": "b", "version": "2", "arch": "x"}]})).await;
    let (_, st) = call(&app, "GET", &format!("/api/servers/{web1_id}/status"), None).await;
    assert_eq!(st["latest"]["packages"]["data"], json!({"count": 2}), "package list not inlined in status");
    let (_, pk) = call(&app, "GET", &format!("/api/servers/{web1_id}/packages"), None).await;
    assert_eq!(pk["data"]["packages"].as_array().unwrap().len(), 2);

    // a failed newer cpu run: the old (critical) cpu data must no longer drive the status
    sqlx::query(
        "INSERT INTO task_runs (task_id, server_id, kind, status, error, started_at, finished_at)
         VALUES ($1, $2, 'cpu', 'failed', 'boom', now() + interval '1 second', now() + interval '1 second')",
    )
    .bind(cpu_tid)
    .bind(web1_id)
    .execute(&pool)
    .await
    .unwrap();
    let (_, st) = call(&app, "GET", &format!("/api/servers/{web1_id}/status"), None).await;
    assert_eq!(st["status"], "yellow", "{st}");
    assert!(st["issues"].as_array().unwrap().iter().any(|i| i["message"] == "Last CPU load run failed: boom"));
    assert_eq!(st["latest"]["cpu"]["data"]["load5"], 9.0, "outdated data is still shown");

    // history oldest first
    let (_, hist) = call(&app, "GET", &format!("/api/servers/{web1_id}/results?kind=cpu"), None).await;
    let hist = hist.as_array().unwrap();
    assert_eq!(hist.len(), 2);
    assert_eq!(hist[0]["data"]["load5"], 0.2);
    assert_eq!(hist[1]["data"]["load5"], 9.0);
    assert_eq!(call(&app, "GET", &format!("/api/servers/{web1_id}/results?kind=bogus"), None).await.0, StatusCode::BAD_REQUEST);

    // unreachable run turns status red with a contact issue
    sqlx::query(
        "INSERT INTO task_runs (task_id, server_id, kind, status, unreachable, error, started_at, finished_at)
         VALUES ($1, $2, 'cpu', 'failed', true, 'Connection refused', now() + interval '1 second', now() + interval '1 second')",
    )
    .bind(cpu_tid)
    .bind(db1["id"].as_i64().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    let (_, all) = call(&app, "GET", "/api/status", None).await;
    let db1_status = all.as_array().unwrap().iter().find(|s| s["server"]["name"] == "db1").unwrap();
    assert_eq!(db1_status["status"], "red");
    assert_eq!(db1_status["issues"][0]["category"], "contact");

    // runs endpoint
    let (_, runs) = call(&app, "GET", &format!("/api/runs?server_id={web1_id}&limit=2"), None).await;
    assert_eq!(runs.as_array().unwrap().len(), 2);
    assert_eq!(runs[0]["server_name"], "web1");
    let (s, run) = call(&app, "GET", &format!("/api/runs/{}", runs[0]["id"]), None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(run["output"].is_string());

    // ---- logs ----
    let (log_id,): (i64,) = sqlx::query_as(
        "INSERT INTO log_files (server_id, path, size_bytes, error_count, warning_count, findings, content)
         VALUES ($1, '/var/log/syslog', 20, 1, 0, $2, 'ok\nERROR boom\n') RETURNING id",
    )
    .bind(web1_id)
    .bind(json!([{"line_no": 2, "severity": "error", "line": "ERROR boom"}]))
    .fetch_one(&pool)
    .await
    .unwrap();
    let (_, logs) = call(&app, "GET", &format!("/api/servers/{web1_id}/logs"), None).await;
    assert_eq!(logs[0]["path"], "/var/log/syslog");
    assert!(logs[0].get("content").is_none());
    let (_, lf) = call(&app, "GET", &format!("/api/logs/{log_id}"), None).await;
    assert_eq!(lf["findings"][0]["line_no"], 2);
    assert!(lf["content"].as_str().unwrap().contains("ERROR boom"));

    // ---- run endpoints validation ----
    let (s, _) = call(&app, "POST", "/api/tasks/999999/run", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // ---- mutes ----
    // web1 is yellow now: upgradable packages + failed cpu run
    let status_of = |id: i64| {
        let app = app.clone();
        async move { call(&app, "GET", &format!("/api/servers/{id}/status"), None).await.1 }
    };
    assert_eq!(status_of(web1_id).await["status"], "yellow");
    for bad in [
        json!({"server_id": web1_id, "category": "bogus", "duration_seconds": 300}),
        json!({"server_id": web1_id, "category": "updates", "duration_seconds": -1}),
    ] {
        assert_eq!(call(&app, "POST", "/api/mutes", Some(bad)).await.0, StatusCode::BAD_REQUEST);
    }
    let (s, _) = call(&app, "POST", "/api/mutes", Some(json!({"server_id": 999999, "category": "*"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, m1) = call(&app, "POST", "/api/mutes",
        Some(json!({"server_id": web1_id, "category": "updates", "duration_seconds": 300, "reason": "patch window"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{m1}");
    assert!(m1["muted_until"].is_string());
    assert_eq!(m1["reason"], "patch window");
    let st = status_of(web1_id).await;
    assert_eq!(st["status"], "yellow", "cpu run failure still active: {st}");
    assert_eq!(st["mutes"].as_array().unwrap().len(), 1);
    let upd = st["issues"].as_array().unwrap().iter().find(|i| i["category"] == "updates").unwrap().clone();
    assert_eq!(upd["muted"], true);

    // mute everything indefinitely => green
    let (_, m2) = call(&app, "POST", "/api/mutes", Some(json!({"server_id": web1_id, "category": "*", "duration_seconds": 0}))).await;
    assert_eq!(m2["muted_until"], Value::Null, "0 = indefinitely");
    assert_eq!(status_of(web1_id).await["status"], "green");
    let (_, all) = call(&app, "GET", "/api/status", None).await;
    let w = all.as_array().unwrap().iter().find(|s| s["server"]["id"] == web1_id).unwrap();
    assert_eq!(w["status"], "green");

    // re-muting replaces (extends) the existing mute
    let (_, m3) = call(&app, "POST", "/api/mutes", Some(json!({"server_id": web1_id, "category": "*", "duration_seconds": 86400}))).await;
    assert_eq!(m3["id"], m2["id"]);
    assert!(m3["muted_until"].is_string());
    let (_, list) = call(&app, "GET", &format!("/api/mutes?server_id={web1_id}"), None).await;
    assert_eq!(list.as_array().unwrap().len(), 2);

    // expired mutes are ignored
    sqlx::query("UPDATE mutes SET muted_until = now() - interval '1 minute' WHERE id = $1")
        .bind(m3["id"].as_i64().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(status_of(web1_id).await["status"], "yellow");
    let (_, list) = call(&app, "GET", "/api/mutes", None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    // unmute
    assert_eq!(call(&app, "DELETE", &format!("/api/mutes/{}", m1["id"]), None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "DELETE", &format!("/api/mutes/{}", m1["id"]), None).await.0, StatusCode::NOT_FOUND);
    let st = status_of(web1_id).await;
    assert!(st["issues"].as_array().unwrap().iter().all(|i| i["muted"] == false));
    assert!(st["mutes"].as_array().unwrap().is_empty());

    // ---- run tasks on a server (db1.invalid never resolves: runs fail without network access) ----
    let db1_id = db1["id"].as_i64().unwrap();
    let upgrade_id = upgrade_task["id"].as_i64().unwrap();
    let run = |body: Option<Value>| {
        let app = app.clone();
        async move { call(&app, "POST", &format!("/api/servers/{db1_id}/run"), body).await }
    };
    // no selection: all enabled monitoring tasks, never the server update
    let enabled_monitoring = sqlx::query_as::<_, (i64,)>(
        "SELECT count(*) FROM tasks WHERE enabled AND kind <> 'upgrade' AND (server_ids = '{}' OR $1 = ANY(server_ids))",
    )
    .bind(db1_id)
    .fetch_one(&pool)
    .await
    .unwrap()
    .0;
    let (s, v) = run(None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["queued"], enabled_monitoring, "{v}");
    // explicit selection, including the update task
    let (s, v) = run(Some(json!({"task_ids": [upgrade_id, upgrade_id]}))).await;
    assert_eq!((s, v["queued"].as_i64()), (StatusCode::OK, Some(1)), "{v}");
    assert_eq!(run(Some(json!({"task_ids": []}))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(run(Some(json!({"task_ids": [999999]}))).await.0, StatusCode::NOT_FOUND);
    let (_, only_web1) = call(&app, "POST", "/api/tasks",
        Some(json!({"name": "web1 only", "kind": "cpu", "server_ids": [web1_id]}))).await;
    let (s, v) = run(Some(json!({"task_ids": [only_web1["id"]]}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");

    // ---- seeding on upgrade from <= 0.0.8 (only the flag `seeded`, 9 kinds) ----
    // new kinds are added once, deleted tasks are not recreated
    sqlx::query("DELETE FROM settings WHERE key = 'seeded_kinds'").execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM tasks WHERE kind IN ('upgrade', 'disk')").execute(&pool).await.unwrap();
    db::seed_default_tasks(&pool).await.unwrap();
    let kinds_now: Vec<(String, bool)> = sqlx::query_as("SELECT kind, periodic FROM tasks ORDER BY kind").fetch_all(&pool).await.unwrap();
    assert!(kinds_now.iter().any(|(k, p)| k == "upgrade" && !p), "upgrade task added, not periodic");
    assert!(!kinds_now.iter().any(|(k, _)| k == "disk"), "deleted task must not come back");
    db::seed_default_tasks(&pool).await.unwrap();
    let n: (i64,) = sqlx::query_as("SELECT count(*) FROM tasks WHERE kind = 'upgrade'").fetch_one(&pool).await.unwrap();
    assert_eq!(n.0, 1, "seeding is idempotent");

    // ---- delete server cascades ----
    assert_eq!(call(&app, "DELETE", &format!("/api/servers/{web1_id}"), None).await.0, StatusCode::NO_CONTENT);
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM results").fetch_one(&pool).await.unwrap();
    assert_eq!(n, 0);
    assert_eq!(call(&app, "GET", &format!("/api/servers/{web1_id}"), None).await.0, StatusCode::NOT_FOUND);
}
