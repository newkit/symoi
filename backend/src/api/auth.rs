//! Login, sessions, user management and the audit log (see `crate::auth`).

use super::ApiJson;
use crate::{
    auth::{self, Access, Role, SESSION_COOKIE, SESSION_IDLE_HOURS, SESSION_MAX_DAYS},
    error::{AppError, AppResult},
    AppState,
};
use axum::{
    extract::{ConnectInfo, MatchedPath, Path, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Extension, Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr};

/// The logged-in user of a request (inserted by [`require_auth`]).
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub id: i64,
    pub username: String,
    pub role: Role,
    pub must_change_password: bool,
    pub token_hash: String,
    pub ip: Option<String>,
}

fn deny(status: StatusCode, msg: &str, code: &str) -> Response {
    (status, Json(json!({ "error": msg, "code": code }))).into_response()
}

/// Client address: the peer, or – when the peer is a local reverse proxy
/// (Vite dev server, the nginx UI container) – the address that proxy saw
/// (last X-Forwarded-For entry; earlier entries can be forged by the client).
pub fn client_ip(headers: &HeaderMap, peer: Option<IpAddr>) -> Option<String> {
    let proxy = peer.is_none_or(|p| match p {
        IpAddr::V4(v) => v.is_loopback() || v.is_private(),
        IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || v.to_ipv4_mapped().is_some_and(|m| m.is_loopback()),
    });
    let forwarded = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .map(|v| v.trim().to_string())
        .filter(|v| v.parse::<IpAddr>().is_ok());
    match (proxy, forwarded) {
        (true, Some(f)) => Some(f),
        _ => peer.map(|p| p.to_canonical().to_string()),
    }
}

fn session_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == SESSION_COOKIE)
        .map(|(_, v)| v.to_string())
        .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Changing requests must come from the UI (JSON body or the X-Symoi header):
/// a form on another web site can send neither without CORS, which Symoi
/// does not allow.
fn csrf_ok(method: &Method, headers: &HeaderMap) -> bool {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return true;
    }
    headers.contains_key("x-symoi")
        || headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("application/json"))
}

/// Middleware of the API router: session cookie → user, permission table.
pub async fn require_auth(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let Some(path) = req.extensions().get::<MatchedPath>().map(|m| m.as_str().trim_start_matches("/api").to_string()) else {
        return next.run(req).await; // unknown endpoint: 404
    };
    if !csrf_ok(req.method(), req.headers()) {
        return deny(StatusCode::FORBIDDEN, "request without the X-Symoi header or a JSON body", "csrf");
    }
    let access = auth::access(req.method(), &path);
    if access == Access::Public {
        return next.run(req).await;
    }
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    let ip = client_ip(req.headers(), peer);
    let Some(token) = session_token(req.headers()) else {
        return deny(StatusCode::UNAUTHORIZED, "login required", "login_required");
    };
    let hash = auth::token_hash(&token);
    let row: Option<(i64, String, String, bool, DateTime<Utc>)> = match sqlx::query_as(&format!(
        "SELECT u.id, u.username, u.role, u.must_change_password, s.last_seen_at
         FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND NOT u.disabled AND s.expires_at > now()
           AND s.last_seen_at > now() - interval '{SESSION_IDLE_HOURS} hours'"
    ))
    .bind(&hash)
    .fetch_optional(&st.pool)
    .await
    {
        Ok(r) => r,
        Err(e) => return AppError::from(e).into_response(),
    };
    let Some((id, username, role, must_change_password, last_seen)) = row else {
        return deny(StatusCode::UNAUTHORIZED, "session expired – please log in again", "login_required");
    };
    if Utc::now() - last_seen > chrono::Duration::seconds(60) {
        let _ = sqlx::query("UPDATE sessions SET last_seen_at = now() WHERE token_hash = $1").bind(&hash).execute(&st.pool).await;
    }
    let role: Role = role.parse().unwrap_or(Role::Viewer);
    if must_change_password && !auth::allowed_before_password_change(&path) {
        return deny(StatusCode::FORBIDDEN, "change your password first", "password_change_required");
    }
    if let Access::Role(min) = access {
        if role < min {
            return deny(StatusCode::FORBIDDEN, &format!("this needs the role {min} (you are {role})"), "forbidden");
        }
    }
    req.extensions_mut().insert(CurrentUser { id, username, role, must_change_password, token_hash: hash, ip });
    next.run(req).await
}

// ---------------- login / logout / me / password ----------------

#[derive(Serialize)]
pub struct Me {
    id: i64,
    username: String,
    role: Role,
    must_change_password: bool,
}

#[derive(Deserialize)]
pub struct LoginInput {
    username: String,
    password: String,
}

fn cookie(st: &AppState, headers: &HeaderMap, value: &str, max_age: i64) -> HeaderValue {
    let https = st.config.cookie_secure
        || headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("https"));
    let secure = if https { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{SESSION_COOKIE}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"))
        .expect("valid cookie")
}

pub async fn login(
    State(st): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    ApiJson(input): ApiJson<LoginInput>,
) -> AppResult<Response> {
    let ip = client_ip(&headers, peer.map(|c| c.0 .0.ip()));
    let name = input.username.trim().to_string();
    // backoff: recent failures for this user name or from this address
    let (failures, last): (i64, Option<DateTime<Utc>>) = sqlx::query_as(&format!(
        "SELECT count(*), max(at) FROM audit_log WHERE action = 'login_failed'
           AND at > now() - interval '{} minutes' AND (lower(detail) = lower($1) OR ($2::text IS NOT NULL AND ip = $2))",
        auth::FAILURE_WINDOW_MINUTES
    ))
    .bind(&name)
    .bind(&ip)
    .fetch_one(&st.pool)
    .await?;
    let wait = auth::backoff_secs(failures) - last.map_or(i64::MAX, |l| (Utc::now() - l).num_seconds());
    if wait > 0 {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, wait.to_string())],
            Json(json!({ "error": format!("too many failed logins – try again in {wait} s"), "code": "backoff" })),
        )
            .into_response());
    }
    let user: Option<(i64, String, String, String, bool, bool)> = sqlx::query_as(
        "SELECT id, username, password_hash, role, must_change_password, disabled FROM users WHERE lower(username) = lower($1)",
    )
    .bind(&name)
    .fetch_optional(&st.pool)
    .await?;
    let ok = match &user {
        Some((_, _, hash, _, _, disabled)) => auth::verify_password(&input.password, hash) && !disabled,
        None => {
            auth::verify_password(&input.password, auth::dummy_hash());
            false
        }
    };
    let Some((id, username, _, role, must_change_password, _)) = user.filter(|_| ok) else {
        // detail = attempted user name (used by the backoff)
        auth::audit(&st.pool, None, ip.as_deref(), "login_failed", &name).await;
        return Err(AppError::Unauthorized("wrong user name or password".into()));
    };
    let (token, hash) = auth::new_token();
    let agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(|s| s.chars().take(300).collect::<String>());
    sqlx::query(&format!(
        "INSERT INTO sessions (token_hash, user_id, expires_at, ip, user_agent) VALUES ($1, $2, now() + interval '{SESSION_MAX_DAYS} days', $3, $4)"
    ))
    .bind(&hash)
    .bind(id)
    .bind(&ip)
    .bind(agent)
    .execute(&st.pool)
    .await?;
    sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1").bind(id).execute(&st.pool).await?;
    sqlx::query("DELETE FROM sessions WHERE expires_at < now() OR last_seen_at < now() - interval '30 days'").execute(&st.pool).await?;
    auth::audit(&st.pool, Some(&username), ip.as_deref(), "login", "").await;
    let me = Me { id, username, role: role.parse().unwrap_or(Role::Viewer), must_change_password };
    Ok(([(header::SET_COOKIE, cookie(&st, &headers, &token, SESSION_MAX_DAYS * 86400))], Json(me)).into_response())
}

pub async fn logout(State(st): State<AppState>, Extension(u): Extension<CurrentUser>, headers: HeaderMap) -> AppResult<Response> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = $1").bind(&u.token_hash).execute(&st.pool).await?;
    auth::audit(&st.pool, Some(&u.username), u.ip.as_deref(), "logout", "").await;
    Ok(([(header::SET_COOKIE, cookie(&st, &headers, "", 0))], StatusCode::NO_CONTENT).into_response())
}

pub async fn me(Extension(u): Extension<CurrentUser>) -> Json<Me> {
    Json(Me { id: u.id, username: u.username, role: u.role, must_change_password: u.must_change_password })
}

#[derive(Deserialize)]
pub struct PasswordInput {
    current_password: String,
    new_password: String,
}

/// Change the own password; ends the user's other sessions.
pub async fn change_password(
    State(st): State<AppState>,
    Extension(u): Extension<CurrentUser>,
    ApiJson(input): ApiJson<PasswordInput>,
) -> AppResult<Json<Me>> {
    let (hash,): (String,) = sqlx::query_as("SELECT password_hash FROM users WHERE id = $1").bind(u.id).fetch_one(&st.pool).await?;
    if !auth::verify_password(&input.current_password, &hash) {
        return Err(AppError::BadRequest("the current password is wrong".into()));
    }
    auth::validate_password(&u.username, &input.new_password).map_err(AppError::BadRequest)?;
    if input.new_password == input.current_password {
        return Err(AppError::BadRequest("choose a password different from the current one".into()));
    }
    sqlx::query("UPDATE users SET password_hash = $2, must_change_password = false, bootstrap_password = NULL WHERE id = $1")
        .bind(u.id)
        .bind(auth::hash_password(&input.new_password))
        .execute(&st.pool)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2").bind(u.id).bind(&u.token_hash).execute(&st.pool).await?;
    auth::audit(&st.pool, Some(&u.username), u.ip.as_deref(), "password_changed", "").await;
    Ok(Json(Me { id: u.id, username: u.username, role: u.role, must_change_password: false }))
}

// ---------------- user management (admin) ----------------

#[derive(Serialize, sqlx::FromRow)]
pub struct UserView {
    id: i64,
    username: String,
    role: String,
    must_change_password: bool,
    disabled: bool,
    created_at: DateTime<Utc>,
    last_login_at: Option<DateTime<Utc>>,
}

const USER_SELECT: &str = "SELECT id, username, role, must_change_password, disabled, created_at, last_login_at FROM users";

async fn user_view(st: &AppState, id: i64) -> AppResult<UserView> {
    sqlx::query_as(&format!("{USER_SELECT} WHERE id = $1"))
        .bind(id)
        .fetch_optional(&st.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("user not found".into()))
}

pub async fn list_users(State(st): State<AppState>) -> AppResult<Json<Vec<UserView>>> {
    Ok(Json(sqlx::query_as(&format!("{USER_SELECT} ORDER BY lower(username)")).fetch_all(&st.pool).await?))
}

#[derive(Deserialize)]
pub struct NewUser {
    username: String,
    role: Role,
}

/// Create a user with a random one-time password (returned once).
pub async fn create_user(
    State(st): State<AppState>,
    Extension(u): Extension<CurrentUser>,
    ApiJson(input): ApiJson<NewUser>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let name = input.username.trim();
    auth::validate_username(name).map_err(AppError::BadRequest)?;
    let pw = auth::random_password();
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO users (username, password_hash, role, must_change_password) VALUES ($1, $2, $3, true) RETURNING id",
    )
    .bind(name)
    .bind(auth::hash_password(&pw))
    .bind(input.role.as_str())
    .fetch_one(&st.pool)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => AppError::Conflict(format!("user '{name}' already exists")),
        e => e.into(),
    })?;
    auth::audit(&st.pool, Some(&u.username), u.ip.as_deref(), "user_created", &format!("{name} ({})", input.role)).await;
    let user = user_view(&st, id).await?;
    Ok((StatusCode::CREATED, Json(json!({ "user": user, "password": pw }))))
}

#[derive(Deserialize)]
pub struct UserUpdate {
    role: Option<Role>,
    disabled: Option<bool>,
}

/// Number of enabled admins other than `id`.
async fn other_admins(st: &AppState, id: i64) -> AppResult<i64> {
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM users WHERE role = 'admin' AND NOT disabled AND id <> $1")
        .bind(id)
        .fetch_one(&st.pool)
        .await?;
    Ok(n)
}

pub async fn update_user(
    State(st): State<AppState>,
    Extension(u): Extension<CurrentUser>,
    Path(id): Path<i64>,
    ApiJson(input): ApiJson<UserUpdate>,
) -> AppResult<Json<UserView>> {
    let before = user_view(&st, id).await?;
    let demote = input.role.is_some_and(|r| r != Role::Admin) && before.role == "admin";
    let disable = input.disabled == Some(true) && !before.disabled;
    if (demote || disable) && before.role == "admin" && other_admins(&st, id).await? == 0 {
        return Err(AppError::Conflict("the last admin cannot be demoted or disabled".into()));
    }
    if disable && id == u.id {
        return Err(AppError::Conflict("you cannot disable your own account".into()));
    }
    sqlx::query("UPDATE users SET role = COALESCE($2, role), disabled = COALESCE($3, disabled) WHERE id = $1")
        .bind(id)
        .bind(input.role.map(|r| r.as_str()))
        .bind(input.disabled)
        .execute(&st.pool)
        .await?;
    let after = user_view(&st, id).await?;
    // new rights apply to new logins only: end the sessions of the user
    if after.role != before.role || after.disabled != before.disabled {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1").bind(id).execute(&st.pool).await?;
        let mut what = Vec::new();
        if after.role != before.role {
            what.push(format!("role {} → {}", before.role, after.role));
        }
        if after.disabled != before.disabled {
            what.push(if after.disabled { "disabled".into() } else { "enabled".into() });
        }
        auth::audit(&st.pool, Some(&u.username), u.ip.as_deref(), "user_changed", &format!("{}: {}", after.username, what.join(", "))).await;
    }
    Ok(Json(after))
}

pub async fn reset_user_password(
    State(st): State<AppState>,
    Extension(u): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let user = user_view(&st, id).await?;
    let pw = auth::reset_password(&st.pool, id).await?;
    auth::audit(&st.pool, Some(&u.username), u.ip.as_deref(), "password_reset", &user.username).await;
    Ok(Json(json!({ "user": user_view(&st, id).await?, "password": pw })))
}

pub async fn delete_user(State(st): State<AppState>, Extension(u): Extension<CurrentUser>, Path(id): Path<i64>) -> AppResult<StatusCode> {
    let user = user_view(&st, id).await?;
    if id == u.id {
        return Err(AppError::Conflict("you cannot delete your own account".into()));
    }
    if user.role == "admin" && !user.disabled && other_admins(&st, id).await? == 0 {
        return Err(AppError::Conflict("the last admin cannot be deleted".into()));
    }
    sqlx::query("DELETE FROM users WHERE id = $1").bind(id).execute(&st.pool).await?;
    auth::audit(&st.pool, Some(&u.username), u.ip.as_deref(), "user_deleted", &user.username).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------- audit log (admin) ----------------

#[derive(Deserialize)]
pub struct AuditQuery {
    limit: Option<i64>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct AuditEntry {
    id: i64,
    at: DateTime<Utc>,
    username: Option<String>,
    ip: Option<String>,
    action: String,
    detail: String,
}

pub async fn audit_log(State(st): State<AppState>, Query(q): Query<AuditQuery>) -> AppResult<Json<Vec<AuditEntry>>> {
    let limit = q.limit.unwrap_or(200).clamp(1, 2000);
    Ok(Json(
        sqlx::query_as("SELECT id, at, username, ip, action, detail FROM audit_log ORDER BY at DESC, id DESC LIMIT $1")
            .bind(limit)
            .fetch_all(&st.pool)
            .await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs {
            m.append(axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        m
    }

    #[test]
    fn client_ip_trusts_only_local_proxies() {
        let fwd = h(&[("x-forwarded-for", "6.6.6.6, 192.0.2.10")]);
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        let container: IpAddr = "10.89.0.5".parse().unwrap();
        let remote: IpAddr = "203.0.113.7".parse().unwrap();
        assert_eq!(client_ip(&fwd, Some(local)).as_deref(), Some("192.0.2.10"), "last entry = seen by the proxy");
        assert_eq!(client_ip(&fwd, Some(container)).as_deref(), Some("192.0.2.10"));
        assert_eq!(client_ip(&fwd, Some(remote)).as_deref(), Some("203.0.113.7"), "forged header ignored");
        assert_eq!(client_ip(&HeaderMap::new(), Some(remote)).as_deref(), Some("203.0.113.7"));
        assert_eq!(client_ip(&h(&[("x-forwarded-for", "garbage")]), Some(local)).as_deref(), Some("127.0.0.1"));
        let mapped: IpAddr = "::ffff:203.0.113.7".parse().unwrap();
        assert_eq!(client_ip(&HeaderMap::new(), Some(mapped)).as_deref(), Some("203.0.113.7"));
    }

    #[test]
    fn session_cookie_parsing() {
        let tok = "a".repeat(64);
        assert_eq!(session_token(&h(&[("cookie", &format!("x=1; {SESSION_COOKIE}={tok}; y=2"))])), Some(tok.clone()));
        assert_eq!(session_token(&h(&[("cookie", "x=1"), ("cookie", &format!("{SESSION_COOKIE}={tok}"))])), Some(tok));
        assert_eq!(session_token(&h(&[("cookie", &format!("{SESSION_COOKIE}=short"))])), None);
        assert_eq!(session_token(&h(&[("cookie", &format!("{SESSION_COOKIE}={}", "z".repeat(64)))])), None);
        assert_eq!(session_token(&HeaderMap::new()), None);
    }

    #[test]
    fn csrf_rules() {
        assert!(csrf_ok(&Method::GET, &HeaderMap::new()));
        assert!(!csrf_ok(&Method::POST, &HeaderMap::new()));
        assert!(!csrf_ok(&Method::POST, &h(&[("content-type", "application/x-www-form-urlencoded")])));
        assert!(!csrf_ok(&Method::POST, &h(&[("content-type", "text/plain")])));
        assert!(csrf_ok(&Method::POST, &h(&[("content-type", "application/json; charset=utf-8")])));
        assert!(csrf_ok(&Method::DELETE, &h(&[("x-symoi", "1")])));
    }
}
