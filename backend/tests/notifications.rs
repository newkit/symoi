//! Notification channels API and the notifier against a throw-away database
//! (TEST_DATABASE_URL, see tests/common). Deliveries go to a local fake
//! webhook server.

mod common;

use axum::http::StatusCode;
use chrono::{Duration, NaiveTime, Utc};
use common::{call, call_as, login, setup};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use symoi::{auth, notify::Notifier};

type Seen = Arc<Mutex<Vec<Value>>>;

/// Fake webhook receiver answering `status`; returns its URL and the bodies.
async fn receiver(status: u16) -> (String, Seen) {
    let seen: Seen = Arc::default();
    let s2 = seen.clone();
    let app = axum::Router::new().fallback(move |body: String| {
        let s2 = s2.clone();
        async move {
            s2.lock().unwrap().push(serde_json::from_str(&body).unwrap_or(Value::Null));
            axum::http::StatusCode::from_u16(status).unwrap()
        }
    });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}/hook"), seen)
}

fn noon() -> NaiveTime {
    NaiveTime::from_hms_opt(12, 0, 0).unwrap()
}

#[tokio::test]
async fn notification_channels_and_notifier() {
    let Some((app, pool, _)) = setup().await else { return };

    // ---- validation ----
    for (body, why) in [
        (json!({"name": "x", "kind": "pager", "config": {}}), "kind"),
        (json!({"name": " ", "kind": "webhook", "config": {"url": "https://h"}}), "name"),
        (json!({"name": "x", "kind": "webhook", "config": {"url": "file:///etc/passwd"}}), "url scheme"),
        (json!({"name": "x", "kind": "webhook", "config": {"url": "https://h"}, "min_severity": "info"}), "severity"),
        (json!({"name": "x", "kind": "webhook", "config": {"url": "https://h"}, "repeat_minutes": 1}), "repeat"),
        (json!({"name": "x", "kind": "webhook", "config": {"url": "https://h"}, "quiet_start": "22:00"}), "quiet end missing"),
        (json!({"name": "x", "kind": "webhook", "config": {"url": "https://h"}, "quiet_start": "22", "quiet_end": "7"}), "quiet format"),
        (json!({"name": "x", "kind": "gotify", "config": {"url": "https://g"}}), "gotify token"),
        (json!({"name": "x", "kind": "email", "config": {"host": "smtp", "from": "a@b.c", "to": ["x\r\nBcc: y@z"]}}), "header injection"),
        (json!({"name": "x", "kind": "webhook", "config": {"url": "https://h"}, "bogus": 1}), "unknown field"),
    ] {
        let (s, v) = call(&app, "POST", "/api/notifications/channels", Some(body)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{why}: {v}");
    }

    // ---- create / list: secrets are never returned ----
    let (s, g) = call(&app, "POST", "/api/notifications/channels", Some(json!({
        "name": "Phone", "kind": "gotify", "config": {"url": "https://gotify.example/", "token": "AppTok"},
        "min_severity": "critical", "repeat_minutes": 60, "quiet_start": "22:00", "quiet_end": "7:00"
    }))).await;
    assert_eq!(s, StatusCode::CREATED, "{g}");
    assert_eq!(g["config"], json!({"url": "https://gotify.example"}));
    assert_eq!(g["secrets_set"], json!(["token"]));
    assert_eq!((g["quiet_start"].as_str(), g["quiet_end"].as_str()), (Some("22:00"), Some("07:00")));
    assert_eq!(g["notify_recovery"], true);
    let gid = g["id"].as_i64().unwrap();
    let (s, _) = call(&app, "POST", "/api/notifications/channels", Some(json!({"name": "Phone", "kind": "webhook", "config": {"url": "https://h"}}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "duplicate name");
    let (_, list) = call(&app, "GET", "/api/notifications/channels", None).await;
    assert!(!list.to_string().contains("AppTok"), "no secret in the list: {list}");

    // update without the token keeps it; the stored value is unchanged
    let (s, u) = call(&app, "PUT", &format!("/api/notifications/channels/{gid}"), Some(json!({
        "name": "Phone", "kind": "gotify", "config": {"url": "https://gotify2.example"}, "min_severity": "warning"
    }))).await;
    assert_eq!(s, StatusCode::OK, "{u}");
    assert_eq!(u["secrets_set"], json!(["token"]));
    assert!(u["quiet_start"].is_null() && u["repeat_minutes"].is_null());
    let (cfg,): (Value,) = sqlx::query_as("SELECT config FROM notification_channels WHERE id = $1").bind(gid).fetch_one(&pool).await.unwrap();
    assert_eq!(cfg, json!({"url": "https://gotify2.example", "token": "AppTok"}));
    // switching the kind does not carry the secret over
    let (s, v) = call(&app, "PUT", &format!("/api/notifications/channels/{gid}"), Some(json!({
        "name": "Phone", "kind": "ntfy", "config": {"topic": "alerts"}
    }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["secrets_set"], json!([]));
    assert_eq!(call(&app, "PUT", "/api/notifications/channels/9999", Some(json!({"name": "n", "kind": "ntfy", "config": {"topic": "t"}}))).await.0, StatusCode::NOT_FOUND);

    // ---- viewers and operators have no access (credentials) ----
    sqlx::query("INSERT INTO users (username, password_hash, role, must_change_password) VALUES ('op', $1, 'operator', false)")
        .bind(auth::hash_password("operator-password"))
        .execute(&pool)
        .await
        .unwrap();
    let op = login(&app, "op", "operator-password").await.unwrap();
    assert_eq!(call_as(&app, Some(&op), "GET", "/api/notifications/channels", None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call_as(&app, Some(&op), "GET", "/api/notifications/log", None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call_as(&app, Some(&op), "POST", &format!("/api/notifications/channels/{gid}/test"), None).await.0, StatusCode::FORBIDDEN);

    // ---- test message ----
    let (url, seen) = receiver(200).await;
    let (s, w) = call(&app, "POST", "/api/notifications/channels", Some(json!({
        "name": "Hook", "kind": "webhook", "config": {"url": url, "authorization": "Bearer x"}
    }))).await;
    assert_eq!(s, StatusCode::CREATED, "{w}");
    let wid = w["id"].as_i64().unwrap();
    let (s, r) = call(&app, "POST", &format!("/api/notifications/channels/{wid}/test"), None).await;
    assert_eq!((s, r["ok"].as_bool()), (StatusCode::OK, Some(true)), "{r}");
    assert_eq!(seen.lock().unwrap()[0]["event"], "test");
    // a failing channel reports the error in the body
    let (bad_url, _) = receiver(500).await;
    let (_, b) = call(&app, "POST", "/api/notifications/channels", Some(json!({"name": "Broken", "kind": "webhook", "config": {"url": bad_url}}))).await;
    let bid = b["id"].as_i64().unwrap();
    let (s, r) = call(&app, "POST", &format!("/api/notifications/channels/{bid}/test"), None).await;
    assert_eq!((s, r["ok"].as_bool()), (StatusCode::OK, Some(false)));
    assert!(r["error"].as_str().unwrap().contains("HTTP 500"), "{r}");
    let (_, log) = call(&app, "GET", "/api/notifications/log", None).await;
    let log = log.as_array().unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!((log[0]["channel_name"].as_str(), log[0]["ok"].as_bool()), (Some("Broken"), Some(false)));
    assert_eq!((log[1]["channel_name"].as_str(), log[1]["event"].as_str()), (Some("Hook"), Some("test")));
    let (_, only) = call(&app, "GET", &format!("/api/notifications/log?channel_id={wid}"), None).await;
    assert_eq!(only.as_array().unwrap().len(), 1);
    // only the webhook channel takes part in the notifier part below
    for id in [gid, bid] {
        sqlx::query("UPDATE notification_channels SET enabled = false WHERE id = $1").bind(id).execute(&pool).await.unwrap();
    }

    // ---- notifier: problem, no repeat, recovery ----
    let (s, srv) = call(&app, "POST", "/api/servers", Some(json!({
        "name": "web9", "hostname": "web9.example", "username": "root", "auth_method": "password", "password": "p"
    }))).await;
    assert_eq!(s, StatusCode::CREATED, "{srv}");
    let sid = srv["id"].as_i64().unwrap();
    let (cpu_tid,): (i64,) = sqlx::query_as("SELECT id FROM tasks WHERE kind = 'cpu' LIMIT 1").fetch_one(&pool).await.unwrap();
    let run = |status: &'static str, unreachable: bool, secs: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query(
                "INSERT INTO task_runs (task_id, server_id, kind, status, unreachable, error, started_at, finished_at)
                 VALUES ($1, $2, 'cpu', $3, $4, CASE WHEN $4 THEN 'Connection refused' END,
                         now() + make_interval(secs => $5), now() + make_interval(secs => $5))",
            )
            .bind(cpu_tid)
            .bind(sid)
            .bind(status)
            .bind(unreachable)
            .bind(secs as f64)
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    seen.lock().unwrap().clear();
    let t0 = Utc::now();
    // warm-up after a (re)start: nothing is sent before the debounce time passed
    let mut warm = Notifier::new(t0, 60);
    run("failed", true, 1).await;
    assert_eq!(warm.tick(&pool, t0, noon()).await.unwrap(), 0);

    let mut n = Notifier::new(t0, 0);
    assert_eq!(n.tick(&pool, t0, noon()).await.unwrap(), 1);
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0]["event"], "problem");
        assert_eq!(seen[0]["server"], "web9");
        assert_eq!(seen[0]["severity"], "critical");
        assert_eq!(seen[0]["new_issues"][0]["category"], "contact");
        assert!(seen[0]["title"].as_str().unwrap().starts_with("CRITICAL web9: Server unreachable"), "{}", seen[0]["title"]);
    }
    assert_eq!(n.tick(&pool, t0 + Duration::seconds(30), noon()).await.unwrap(), 0, "unchanged: no second message");
    // quiet hours hold messages back
    sqlx::query("UPDATE notification_channels SET quiet_start = '11:00', quiet_end = '13:00' WHERE id = $1").bind(wid).execute(&pool).await.unwrap();
    run("success", false, 2).await;
    assert_eq!(n.tick(&pool, t0 + Duration::seconds(60), noon()).await.unwrap(), 0, "quiet hours");
    sqlx::query("UPDATE notification_channels SET quiet_start = NULL, quiet_end = NULL WHERE id = $1").bind(wid).execute(&pool).await.unwrap();
    assert_eq!(n.tick(&pool, t0 + Duration::seconds(90), noon()).await.unwrap(), 1);
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[1]["event"], "recovery");
        assert_eq!(seen[1]["resolved_issues"][0]["category"], "contact");
    }

    // ---- muted issues are not notified ----
    let (s, _) = call(&app, "POST", "/api/mutes", Some(json!({"server_id": sid, "category": "contact"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    run("failed", true, 3).await;
    assert_eq!(n.tick(&pool, t0 + Duration::seconds(120), noon()).await.unwrap(), 0, "muted");

    // ---- failed delivery: logged, retried after a pause ----
    let (_, m) = call(&app, "GET", "/api/mutes", None).await;
    let mute_id = m[0]["id"].as_i64().unwrap();
    call(&app, "DELETE", &format!("/api/mutes/{mute_id}"), None).await;
    sqlx::query("UPDATE notification_channels SET enabled = false WHERE id = $1").bind(wid).execute(&pool).await.unwrap();
    sqlx::query("UPDATE notification_channels SET enabled = true WHERE id = $1").bind(bid).execute(&pool).await.unwrap();
    let t1 = t0 + Duration::seconds(150);
    assert_eq!(n.tick(&pool, t1, noon()).await.unwrap(), 1);
    assert_eq!(n.tick(&pool, t1 + Duration::seconds(60), noon()).await.unwrap(), 0, "pause after a failure");
    assert_eq!(n.tick(&pool, t1 + Duration::seconds(301), noon()).await.unwrap(), 1, "retried");
    let (_, log) = call(&app, "GET", &format!("/api/notifications/log?channel_id={bid}"), None).await;
    let log = log.as_array().unwrap();
    assert_eq!(log.len(), 3, "test + 2 attempts");
    assert_eq!((log[0]["event"].as_str(), log[0]["ok"].as_bool(), log[0]["server_name"].as_str()), (Some("problem"), Some(false), Some("web9")));

    // ---- updating a channel starts over; deleting removes its state ----
    let (n_state,): (i64,) = sqlx::query_as("SELECT count(*) FROM notification_state WHERE channel_id = $1").bind(wid).fetch_one(&pool).await.unwrap();
    assert_eq!(n_state, 1);
    let (s, _) = call(&app, "PUT", &format!("/api/notifications/channels/{wid}"), Some(json!({"name": "Hook", "kind": "webhook", "config": {"url": url}}))).await;
    assert_eq!(s, StatusCode::OK);
    let (n_state,): (i64,) = sqlx::query_as("SELECT count(*) FROM notification_state WHERE channel_id = $1").bind(wid).fetch_one(&pool).await.unwrap();
    assert_eq!(n_state, 0);
    let (_, w) = call(&app, "GET", "/api/notifications/channels", None).await;
    let hook = w.as_array().unwrap().iter().find(|c| c["name"] == "Hook").unwrap().clone();
    assert_eq!(hook["secrets_set"], json!(["authorization"]), "kept across the update");
    assert_eq!(call(&app, "DELETE", &format!("/api/notifications/channels/{wid}"), None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "DELETE", &format!("/api/notifications/channels/{wid}"), None).await.0, StatusCode::NOT_FOUND);
    let (_, log) = call(&app, "GET", "/api/notifications/log", None).await;
    assert!(log.as_array().unwrap().iter().any(|e| e["channel_name"] == "Hook" && e["channel_id"].is_null()), "log entries stay");
    // audit trail
    let (_, audit) = call(&app, "GET", "/api/audit", None).await;
    let actions: Vec<&str> = audit.as_array().unwrap().iter().filter_map(|e| e["action"].as_str()).collect();
    for a in ["notification_channel_created", "notification_channel_updated", "notification_channel_deleted"] {
        assert!(actions.contains(&a), "{a} in {actions:?}");
    }
}
