//! Shared setup of the API tests: a wiped test database, the router and a
//! logged-in admin session (cookie) used by `call`.
#![allow(dead_code)]

use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{path::PathBuf, sync::Arc, time::Duration};
use symoi::{ansible::Runner, api, auth, config::Config, db, executor::Executor, AppState};
use tower::ServiceExt;

pub async fn setup() -> Option<(Router, PgPool, Executor)> {
    // scripts/lib/config.sh exports an empty string when testing.database_url
    // is unset in config.yaml – skip for both unset and empty.
    let Some(url) = std::env::var("TEST_DATABASE_URL").ok().filter(|u| !u.is_empty()) else {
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
        custom_playbooks: true,
        cookie_secure: false,
    };
    let executor = Executor::new(pool.clone(), Runner::from_config(&config), 2);
    let state = AppState { pool: pool.clone(), config: Arc::new(config), executor: executor.clone(), net: symoi::capture::CaptureManager::new() };
    let app = api::router(state);
    // admin used by `call`
    let pw = "test-admin-password";
    sqlx::query("INSERT INTO users (username, password_hash, role, must_change_password) VALUES ('tester', $1, 'admin', false)")
        .bind(auth::hash_password(pw))
        .execute(&pool)
        .await
        .unwrap();
    let cookie = login(&app, "tester", pw).await.expect("tester login");
    *ADMIN_COOKIE.lock().unwrap() = Some(cookie);
    Some((app, pool, executor))
}

static ADMIN_COOKIE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Log in, returns the cookie ("symoi_session=…") or None.
pub async fn login(app: &Router, user: &str, pw: &str) -> Option<String> {
    let req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(json!({"username": user, "password": pw}).to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    if resp.status() != StatusCode::OK {
        return None;
    }
    let c = resp.headers().get("set-cookie")?.to_str().ok()?;
    Some(c.split(';').next()?.to_string())
}

/// Request as the admin of `setup`.
pub async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let cookie = ADMIN_COOKIE.lock().unwrap().clone();
    call_as(app, cookie.as_deref(), method, uri, body).await
}

/// Request with the given session cookie (None = not logged in).
pub async fn call_as(app: &Router, cookie: Option<&str>, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let (s, _, v) = call_full(app, cookie, method, uri, body, true).await;
    (s, v)
}

/// Request returning the response headers too; `ui` adds the X-Symoi header the UI sends.
pub async fn call_full(
    app: &Router,
    cookie: Option<&str>,
    method: &str,
    uri: &str,
    body: Option<Value>,
    ui: bool,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(c) = cookie {
        req = req.header("cookie", c);
    }
    if ui {
        req = req.header("x-symoi", "1");
    }
    let body = match body {
        Some(b) => {
            req = req.header("content-type", "application/json");
            Body::from(b.to_string())
        }
        None => Body::empty(),
    };
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
    (status, headers, v)
}


/// Session cookie of the admin of `setup`.
pub fn admin_cookie() -> String {
    ADMIN_COOKIE.lock().unwrap().clone().expect("setup() ran")
}
