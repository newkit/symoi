//! Login, sessions, roles and user management against a real database
//! (TEST_DATABASE_URL, see tests/api.rs – the schema is wiped).

mod common;

use axum::http::StatusCode;
use common::{call_as, call_full, login, setup};
use serde_json::{json, Value};
use symoi::auth;

/// Create a user via the API, return (id, one-time password).
async fn add_user(app: &axum::Router, admin: &str, name: &str, role: &str) -> (i64, String) {
    let (s, v) = call_as(app, Some(admin), "POST", "/api/users", Some(json!({"username": name, "role": role}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["user"]["must_change_password"], true);
    (v["user"]["id"].as_i64().unwrap(), v["password"].as_str().unwrap().to_string())
}

/// Log in and set a new password (forced change), return the cookie.
async fn activate(app: &axum::Router, name: &str, one_time: &str, new_pw: &str) -> String {
    let c = login(app, name, one_time).await.expect("login with the one-time password");
    let (s, v) = call_as(app, Some(&c), "POST", "/api/auth/password", Some(json!({"current_password": one_time, "new_password": new_pw}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    c
}

#[tokio::test]
async fn auth_end_to_end() {
    let Some((app, pool, _executor)) = setup().await else { return };

    // ---- public and protected endpoints ----
    let (s, _) = call_as(&app, None, "GET", "/api/health", None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call_as(&app, None, "GET", "/api/version", None).await;
    assert_eq!(s, StatusCode::OK);
    for (m, u) in [("GET", "/api/servers"), ("GET", "/api/status"), ("GET", "/api/auth/me"), ("POST", "/api/tasks/1/run"), ("GET", "/api/users")] {
        let (s, v) = call_as(&app, None, m, u, None).await;
        assert_eq!((s, v["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("login_required")), "{m} {u}");
    }
    let (s, _) = call_as(&app, Some("symoi_session=0000000000000000000000000000000000000000000000000000000000000000"), "GET", "/api/servers", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "unknown session");
    let (s, _) = call_as(&app, None, "GET", "/api/nope", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // ---- CSRF: changing requests need JSON or X-Symoi ----
    let admin = common::login(&app, "tester", "test-admin-password").await.unwrap();
    let (s, _, v) = call_full(&app, Some(&admin), "DELETE", "/api/mutes/999", None, false).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("csrf")));
    let (s, _, _) = call_full(&app, Some(&admin), "DELETE", "/api/mutes/999", None, true).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "passes with the header");

    // ---- initial admin: created once, printed until changed ----
    sqlx::query("DELETE FROM users").execute(&pool).await.unwrap();
    let (user, pw) = auth::ensure_initial_admin(&pool).await.unwrap().expect("initial admin");
    assert_eq!(user, "admin");
    assert_eq!(auth::ensure_initial_admin(&pool).await.unwrap(), Some((user.clone(), pw.clone())), "same password on the next start");
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM users").fetch_one(&pool).await.unwrap();
    assert_eq!(n, 1);
    let (s, h, v) = call_full(&app, None, "POST", "/api/auth/login", Some(json!({"username": "Admin", "password": pw})), true).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((v["role"].as_str(), v["must_change_password"].as_bool()), (Some("admin"), Some(true)), "user names are case-insensitive");
    let set_cookie = h.get("set-cookie").unwrap().to_str().unwrap().to_string();
    for part in ["HttpOnly", "SameSite=Strict", "Path=/", "Max-Age="] {
        assert!(set_cookie.contains(part), "{set_cookie}");
    }
    assert!(!set_cookie.contains("Secure"), "plain HTTP");
    let c = set_cookie.split(';').next().unwrap().to_string();
    // before the password change only me / password / logout work
    let (s, v) = call_as(&app, Some(&c), "GET", "/api/servers", None).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("password_change_required")));
    let (s, v) = call_as(&app, Some(&c), "GET", "/api/auth/me", None).await;
    assert_eq!((s, v["username"].as_str()), (StatusCode::OK, Some("admin")));
    // password rules
    for (cur, new, why) in [
        ("wrong", "a long new password", "current password is wrong"),
        (pw.as_str(), "short", "at least 12"),
        (pw.as_str(), pw.as_str(), "different"),
    ] {
        let (s, v) = call_as(&app, Some(&c), "POST", "/api/auth/password", Some(json!({"current_password": cur, "new_password": new}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{why}");
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    }
    let other = login(&app, "admin", &pw).await.unwrap();
    let (s, v) = call_as(&app, Some(&c), "POST", "/api/auth/password", Some(json!({"current_password": pw, "new_password": "admin password 2026"}))).await;
    assert_eq!((s, v["must_change_password"].as_bool()), (StatusCode::OK, Some(false)));
    assert_eq!(auth::ensure_initial_admin(&pool).await.unwrap(), None, "no longer printed");
    let (s, _) = call_as(&app, Some(&c), "GET", "/api/servers", None).await;
    assert_eq!(s, StatusCode::OK, "current session continues");
    let (s, _) = call_as(&app, Some(&other), "GET", "/api/auth/me", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "other sessions end with the password change");
    assert!(login(&app, "admin", &pw).await.is_none(), "old password");
    let admin = login(&app, "admin", "admin password 2026").await.unwrap();

    // ---- user management ----
    let (op_id, op_pw) = add_user(&app, &admin, "olivia", "operator").await;
    let (vw_id, vw_pw) = add_user(&app, &admin, "victor", "viewer").await;
    let (s, _) = call_as(&app, Some(&admin), "POST", "/api/users", Some(json!({"username": "OLIVIA", "role": "viewer"}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "case-insensitive unique");
    for bad in [json!({"username": "bad name", "role": "viewer"}), json!({"username": "x", "role": "root"})] {
        let (s, _) = call_as(&app, Some(&admin), "POST", "/api/users", Some(bad.clone())).await;
        assert!(s.is_client_error(), "{bad}");
    }
    let op = activate(&app, "olivia", &op_pw, "operator password!").await;
    let vw = activate(&app, "victor", &vw_pw, "viewer password!!").await;
    let (_, users) = call_as(&app, Some(&admin), "GET", "/api/users", None).await;
    let names: Vec<_> = users.as_array().unwrap().iter().map(|u| u["username"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["admin", "olivia", "victor"]);
    assert!(users[0].get("password_hash").is_none() && users[0].get("bootstrap_password").is_none(), "no secrets: {users}");

    // ---- roles ----
    let (_, server) = call_as(&app, Some(&admin), "POST", "/api/servers", Some(json!({"name": "r1", "hostname": "127.0.0.1", "username": "nobody", "auth_method": "password", "password": "x"}))).await;
    let sid = server["id"].as_i64().expect("server created");
    let (_, tasks) = call_as(&app, Some(&admin), "GET", "/api/tasks", None).await;
    let ping = tasks.as_array().unwrap().iter().find(|t| t["kind"] == "cpu").unwrap()["id"].as_i64().unwrap();
    let checks: &[(&str, String, Option<Value>, StatusCode, StatusCode)] = &[
        // (method, uri, body, viewer, operator)
        ("GET", "/api/servers".into(), None, StatusCode::OK, StatusCode::OK),
        ("GET", format!("/api/servers/{sid}/status"), None, StatusCode::OK, StatusCode::OK),
        ("GET", "/api/runs".into(), None, StatusCode::OK, StatusCode::OK),
        ("GET", "/api/settings".into(), None, StatusCode::OK, StatusCode::OK),
        ("GET", "/api/mutes".into(), None, StatusCode::OK, StatusCode::OK),
        ("POST", format!("/api/tasks/{ping}/run"), Some(json!({"server_id": sid})), StatusCode::FORBIDDEN, StatusCode::OK),
        ("POST", "/api/mutes".into(), Some(json!({"server_id": sid, "category": "updates", "duration_seconds": 300})), StatusCode::FORBIDDEN, StatusCode::CREATED),
        ("GET", "/api/net-analysis/state".into(), None, StatusCode::FORBIDDEN, StatusCode::OK),
        ("GET", format!("/api/console/{sid}"), None, StatusCode::FORBIDDEN, StatusCode::OK),
        ("GET", format!("/api/console/{sid}/ws"), None, StatusCode::FORBIDDEN, StatusCode::BAD_REQUEST),
        ("POST", "/api/servers".into(), Some(json!({"name": "r2", "hostname": "h"})), StatusCode::FORBIDDEN, StatusCode::FORBIDDEN),
        ("PUT", "/api/settings".into(), Some(json!({})), StatusCode::FORBIDDEN, StatusCode::FORBIDDEN),
        ("GET", "/api/ssh-keys".into(), None, StatusCode::FORBIDDEN, StatusCode::FORBIDDEN),
        ("GET", "/api/settings/llm".into(), None, StatusCode::FORBIDDEN, StatusCode::FORBIDDEN),
        ("GET", "/api/config/export".into(), None, StatusCode::FORBIDDEN, StatusCode::FORBIDDEN),
        ("GET", "/api/users".into(), None, StatusCode::FORBIDDEN, StatusCode::FORBIDDEN),
        ("GET", "/api/audit".into(), None, StatusCode::FORBIDDEN, StatusCode::FORBIDDEN),
        ("DELETE", format!("/api/servers/{sid}"), None, StatusCode::FORBIDDEN, StatusCode::FORBIDDEN),
    ];
    for (m, u, b, want_viewer, want_op) in checks {
        let (s, v) = call_as(&app, Some(&vw), m, u, b.clone()).await;
        assert_eq!(s, *want_viewer, "viewer {m} {u}: {v}");
        if s == StatusCode::FORBIDDEN {
            assert_eq!(v["code"], "forbidden");
        }
        let (s, v) = call_as(&app, Some(&op), m, u, b.clone()).await;
        assert_eq!(s, *want_op, "operator {m} {u}: {v}");
    }
    // the run records who started it
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let (_, runs) = call_as(&app, Some(&vw), "GET", &format!("/api/runs?server_id={sid}"), None).await;
    assert_eq!(runs[0]["triggered_by"], "olivia", "{runs}");
    let (s, _) = call_as(&app, Some(&op), "PUT", &format!("/api/users/{op_id}"), Some(json!({"role": "admin"}))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "no self-promotion");

    // ---- role change / disable end the sessions ----
    let (s, v) = call_as(&app, Some(&admin), "PUT", &format!("/api/users/{vw_id}"), Some(json!({"role": "operator"}))).await;
    assert_eq!((s, v["role"].as_str()), (StatusCode::OK, Some("operator")));
    let (s, _) = call_as(&app, Some(&vw), "GET", "/api/servers", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "session ended with the role change");
    let vw = login(&app, "victor", "viewer password!!").await.unwrap();
    let (s, _) = call_as(&app, Some(&vw), "GET", "/api/net-analysis/state", None).await;
    assert_eq!(s, StatusCode::OK, "new role applies");
    let (s, _) = call_as(&app, Some(&admin), "PUT", &format!("/api/users/{vw_id}"), Some(json!({"disabled": true}))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call_as(&app, Some(&vw), "GET", "/api/servers", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert!(login(&app, "victor", "viewer password!!").await.is_none(), "disabled users cannot log in");

    // ---- password reset by an admin ----
    let (s, v) = call_as(&app, Some(&admin), "POST", &format!("/api/users/{op_id}/reset-password"), None).await;
    assert_eq!((s, v["user"]["must_change_password"].as_bool()), (StatusCode::OK, Some(true)));
    let new_pw = v["password"].as_str().unwrap().to_string();
    let (s, _) = call_as(&app, Some(&op), "GET", "/api/servers", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "sessions ended");
    let op = login(&app, "olivia", &new_pw).await.unwrap();
    let (s, v) = call_as(&app, Some(&op), "GET", "/api/servers", None).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("password_change_required")));

    // ---- the last admin is protected ----
    let (_, me) = call_as(&app, Some(&admin), "GET", "/api/auth/me", None).await;
    let admin_id = me["id"].as_i64().unwrap();
    let (s, v) = call_as(&app, Some(&admin), "PUT", &format!("/api/users/{admin_id}"), Some(json!({"role": "viewer"}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert!(v["error"].as_str().unwrap().contains("last admin"));
    let (s, _) = call_as(&app, Some(&admin), "DELETE", &format!("/api/users/{admin_id}"), None).await;
    assert_eq!(s, StatusCode::CONFLICT, "own account");
    let (s, _) = call_as(&app, Some(&admin), "PUT", &format!("/api/users/{admin_id}"), Some(json!({"disabled": true}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    // with a second admin the first one can be demoted
    let (s, _) = call_as(&app, Some(&admin), "PUT", &format!("/api/users/{op_id}"), Some(json!({"role": "admin"}))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call_as(&app, Some(&admin), "DELETE", &format!("/api/users/{vw_id}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    // ---- logout ----
    let c = login(&app, "admin", "admin password 2026").await.unwrap();
    let (s, h, _) = call_full(&app, Some(&c), "POST", "/api/auth/logout", None, true).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(h.get("set-cookie").unwrap().to_str().unwrap().contains("Max-Age=0"));
    let (s, _) = call_as(&app, Some(&c), "GET", "/api/servers", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // ---- sessions expire ----
    let c = login(&app, "admin", "admin password 2026").await.unwrap();
    sqlx::query("UPDATE sessions SET last_seen_at = now() - interval '13 hours' WHERE token_hash = $1")
        .bind(auth::token_hash(c.trim_start_matches("symoi_session=")))
        .execute(&pool)
        .await
        .unwrap();
    let (s, _) = call_as(&app, Some(&c), "GET", "/api/servers", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "idle timeout");

    // ---- login backoff after 5 failures ----
    // (earlier failed logins of this test would count too)
    sqlx::query("UPDATE audit_log SET at = at - interval '1 hour' WHERE action = 'login_failed'").execute(&pool).await.unwrap();
    for _ in 0..5 {
        let (s, _) = call_as(&app, None, "POST", "/api/auth/login", Some(json!({"username": "admin", "password": "nope"}))).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
    }
    let (s, h, v) = call_full(&app, None, "POST", "/api/auth/login", Some(json!({"username": "admin", "password": "admin password 2026"})), true).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("backoff")), "even the right password waits");
    assert!(h.get("retry-after").is_some());
    let (s, _) = call_as(&app, None, "POST", "/api/auth/login", Some(json!({"username": "nobody", "password": "x"}))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "other user names are not blocked (no client address in tests)");
    sqlx::query("UPDATE audit_log SET at = at - interval '1 hour' WHERE action = 'login_failed'").execute(&pool).await.unwrap();
    assert!(login(&app, "admin", "admin password 2026").await.is_some(), "after the window");

    // ---- audit log ----
    let admin = login(&app, "admin", "admin password 2026").await.unwrap();
    let (s, log) = call_as(&app, Some(&admin), "GET", "/api/audit?limit=500", None).await;
    assert_eq!(s, StatusCode::OK);
    let actions: Vec<_> = log.as_array().unwrap().iter().map(|e| e["action"].as_str().unwrap()).collect();
    for a in ["login", "login_failed", "logout", "password_changed", "user_created", "user_changed", "password_reset", "user_deleted"] {
        assert!(actions.contains(&a), "{a} missing in {actions:?}");
    }
    let changed = log.as_array().unwrap().iter().find(|e| e["action"] == "user_changed").unwrap();
    assert_eq!(changed["username"], "admin");
}
