//! Notification channels and the delivery log (admins only: the channels
//! hold credentials). Secrets are never returned; see `notify::merge_secrets`.

use super::{ApiJson, CurrentUser};
use crate::{
    auth,
    error::{AppError, AppResult},
    notify::{self, ChannelKind, ChannelRow, CHANNEL_COLS},
    AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Extension, Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::types::Json as SqlJson;

#[derive(Serialize)]
pub struct Channel {
    id: i64,
    name: String,
    kind: String,
    enabled: bool,
    /// settings without secrets
    config: Value,
    /// names of the secret settings that are set (password, token, authorization)
    secrets_set: Vec<String>,
    min_severity: String,
    notify_recovery: bool,
    repeat_minutes: Option<i32>,
    quiet_start: Option<String>,
    quiet_end: Option<String>,
    created_at: DateTime<Utc>,
}

impl From<ChannelRow> for Channel {
    fn from(r: ChannelRow) -> Self {
        let (config, secrets_set) = match r.kind() {
            Some(k) => notify::public_config(k, &r.config.0),
            None => (json!({}), vec![]),
        };
        Self {
            id: r.id,
            name: r.name,
            kind: r.kind,
            enabled: r.enabled,
            config,
            secrets_set,
            min_severity: r.min_severity,
            notify_recovery: r.notify_recovery,
            repeat_minutes: r.repeat_minutes,
            quiet_start: r.quiet_start,
            quiet_end: r.quiet_end,
            created_at: r.created_at,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_min() -> String {
    "warning".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelInput {
    name: String,
    kind: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    config: Value,
    #[serde(default = "default_min")]
    min_severity: String,
    #[serde(default = "default_true")]
    notify_recovery: bool,
    #[serde(default)]
    repeat_minutes: Option<i32>,
    #[serde(default)]
    quiet_start: Option<String>,
    #[serde(default)]
    quiet_end: Option<String>,
}

struct Valid {
    name: String,
    kind: ChannelKind,
    config: Value,
    quiet: Option<(String, String)>,
}

/// Validates the input; `old` = the stored channel for updates (secrets).
fn validate(input: &ChannelInput, old: Option<&ChannelRow>) -> Result<Valid, String> {
    let name = input.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err("name: 1–100 characters are required".into());
    }
    let kind = ChannelKind::parse(&input.kind).ok_or("kind must be email, webhook, ntfy or gotify")?;
    if !matches!(input.min_severity.as_str(), "warning" | "critical") {
        return Err("min_severity must be warning or critical".into());
    }
    if input.repeat_minutes.is_some_and(|m| !(5..=10080).contains(&m)) {
        return Err("repeat_minutes must be 5–10080 (one week) or empty".into());
    }
    let blank = |s: &Option<String>| s.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(String::from);
    let quiet = match (blank(&input.quiet_start), blank(&input.quiet_end)) {
        (None, None) => None,
        (Some(s), Some(e)) => {
            let (Some(s), Some(e)) = (notify::parse_hhmm(&s), notify::parse_hhmm(&e)) else {
                return Err("quiet hours: times as HH:MM".into());
            };
            Some((s.format("%H:%M").to_string(), e.format("%H:%M").to_string()))
        }
        _ => return Err("quiet hours need a start and an end".into()),
    };
    let mut config = if input.config.is_null() { json!({}) } else { input.config.clone() };
    // stored secrets apply only to a channel of the same kind
    let old_cfg = old.filter(|o| o.kind == kind.as_str()).map(|o| &o.config.0);
    notify::merge_secrets(kind, &mut config, old_cfg);
    let config = notify::validate_config(kind, &config)?;
    Ok(Valid { name, kind, config, quiet })
}

async fn load(st: &AppState, id: i64) -> AppResult<ChannelRow> {
    sqlx::query_as(&format!("SELECT {CHANNEL_COLS} FROM notification_channels WHERE id = $1"))
        .bind(id)
        .fetch_optional(&st.pool)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("notification channel {id} not found")))
}

fn conflict(name: &str) -> impl FnOnce(sqlx::Error) -> AppError + '_ {
    move |e| match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => AppError::Conflict(format!("a channel named '{name}' already exists")),
        e => e.into(),
    }
}

pub async fn list(State(st): State<AppState>) -> AppResult<Json<Vec<Channel>>> {
    let rows: Vec<ChannelRow> =
        sqlx::query_as(&format!("SELECT {CHANNEL_COLS} FROM notification_channels ORDER BY name")).fetch_all(&st.pool).await?;
    Ok(Json(rows.into_iter().map(Channel::from).collect()))
}

pub async fn create(
    State(st): State<AppState>,
    Extension(u): Extension<CurrentUser>,
    ApiJson(input): ApiJson<ChannelInput>,
) -> AppResult<(StatusCode, Json<Channel>)> {
    let v = validate(&input, None).map_err(AppError::BadRequest)?;
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO notification_channels (name, kind, enabled, config, min_severity, notify_recovery, repeat_minutes, quiet_start, quiet_end)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(&v.name)
    .bind(v.kind.as_str())
    .bind(input.enabled)
    .bind(SqlJson(&v.config))
    .bind(&input.min_severity)
    .bind(input.notify_recovery)
    .bind(input.repeat_minutes)
    .bind(v.quiet.as_ref().map(|q| &q.0))
    .bind(v.quiet.as_ref().map(|q| &q.1))
    .fetch_one(&st.pool)
    .await
    .map_err(conflict(&v.name))?;
    auth::audit(&st.pool, Some(&u.username), u.ip.as_deref(), "notification_channel_created", &format!("{} ({})", v.name, v.kind.as_str())).await;
    Ok((StatusCode::CREATED, Json(load(&st, id).await?.into())))
}

pub async fn update(
    State(st): State<AppState>,
    Extension(u): Extension<CurrentUser>,
    Path(id): Path<i64>,
    ApiJson(input): ApiJson<ChannelInput>,
) -> AppResult<Json<Channel>> {
    let old = load(&st, id).await?;
    let v = validate(&input, Some(&old)).map_err(AppError::BadRequest)?;
    let mut tx = st.pool.begin().await?;
    sqlx::query(
        "UPDATE notification_channels SET name = $2, kind = $3, enabled = $4, config = $5, min_severity = $6,
            notify_recovery = $7, repeat_minutes = $8, quiet_start = $9, quiet_end = $10 WHERE id = $1",
    )
    .bind(id)
    .bind(&v.name)
    .bind(v.kind.as_str())
    .bind(input.enabled)
    .bind(SqlJson(&v.config))
    .bind(&input.min_severity)
    .bind(input.notify_recovery)
    .bind(input.repeat_minutes)
    .bind(v.quiet.as_ref().map(|q| &q.0))
    .bind(v.quiet.as_ref().map(|q| &q.1))
    .execute(&mut *tx)
    .await
    .map_err(conflict(&v.name))?;
    // start over: open issues are reported once more under the new settings
    // (otherwise e.g. a raised minimum severity would look like a recovery)
    sqlx::query("DELETE FROM notification_state WHERE channel_id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    auth::audit(&st.pool, Some(&u.username), u.ip.as_deref(), "notification_channel_updated", &v.name).await;
    Ok(Json(load(&st, id).await?.into()))
}

pub async fn delete(
    State(st): State<AppState>,
    Extension(u): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    let old = load(&st, id).await?;
    sqlx::query("DELETE FROM notification_channels WHERE id = $1").bind(id).execute(&st.pool).await?;
    auth::audit(&st.pool, Some(&u.username), u.ip.as_deref(), "notification_channel_deleted", &old.name).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends a test message; a failure is reported in the body, not as an HTTP error.
pub async fn test(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Value>> {
    let ch = load(&st, id).await?;
    let r = notify::send_test(&st.pool, &ch).await;
    Ok(Json(json!({ "ok": r.is_ok(), "error": r.err() })))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct LogEntry {
    id: i64,
    at: DateTime<Utc>,
    channel_id: Option<i64>,
    channel_name: String,
    server_id: Option<i64>,
    server_name: Option<String>,
    event: String,
    title: String,
    ok: bool,
    error: Option<String>,
}

#[derive(Deserialize)]
pub struct LogQuery {
    limit: Option<i64>,
    channel_id: Option<i64>,
}

pub async fn log(State(st): State<AppState>, Query(q): Query<LogQuery>) -> AppResult<Json<Vec<LogEntry>>> {
    let rows = sqlx::query_as(
        "SELECT id, at, channel_id, channel_name, server_id, server_name, event, title, ok, error FROM notification_log
         WHERE $2::bigint IS NULL OR channel_id = $2 ORDER BY at DESC, id DESC LIMIT $1",
    )
    .bind(q.limit.unwrap_or(100).clamp(1, 1000))
    .bind(q.channel_id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}
