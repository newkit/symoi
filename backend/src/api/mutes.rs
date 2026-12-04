use super::ApiJson;
use crate::{
    db::{self, MUTE_COLS},
    error::{AppError, AppResult},
    kinds::TaskKind,
    models::{Mute, MuteInput},
    settings::MAX_MUTE_SECONDS,
    status::MUTE_ALL,
    AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct MutesQuery {
    server_id: Option<i64>,
}

/// Active (not expired) mutes, optionally for one server.
pub async fn list(State(st): State<AppState>, Query(q): Query<MutesQuery>) -> AppResult<Json<Vec<Mute>>> {
    Ok(Json(db::active_mutes(&st.pool, q.server_id).await?))
}

fn valid_category(c: &str) -> bool {
    c == MUTE_ALL || c == "contact" || c.parse::<TaskKind>().is_ok()
}

/// Mute an alarm category of a server, or only one entry of it (`subject`,
/// e.g. one of several full filesystems). Muting the same category / entry
/// again replaces the previous mute (e.g. to extend it).
pub async fn create(State(st): State<AppState>, ApiJson(input): ApiJson<MuteInput>) -> AppResult<(StatusCode, Json<Mute>)> {
    if !valid_category(&input.category) {
        return Err(AppError::BadRequest(format!(
            "unknown category '{}' (use a task kind, 'contact' or '*' for all alarms)",
            input.category
        )));
    }
    let subject = input.subject.as_deref().unwrap_or("").trim().to_string();
    if subject.len() > 500 {
        return Err(AppError::BadRequest("subject is too long".into()));
    }
    if input.category == MUTE_ALL && !subject.is_empty() {
        return Err(AppError::BadRequest("muting all alarms ('*') takes no subject".into()));
    }
    let duration = input.duration_seconds.filter(|d| *d != 0);
    if let Some(d) = duration {
        if !(1..=MAX_MUTE_SECONDS).contains(&d) {
            return Err(AppError::BadRequest("duration_seconds must be between 1 second and 10 years (0 or null = indefinitely)".into()));
        }
    }
    if db::server_row(&st.pool, input.server_id).await?.is_none() {
        return Err(AppError::NotFound("server not found".into()));
    }
    let mute: Mute = sqlx::query_as(&format!(
        "INSERT INTO mutes (server_id, category, muted_until, reason, subject)
         VALUES ($1, $2, CASE WHEN $3::bigint IS NULL THEN NULL ELSE now() + make_interval(secs => $3::bigint) END, $4, $5)
         ON CONFLICT (server_id, category, subject) DO UPDATE
           SET muted_until = EXCLUDED.muted_until, reason = EXCLUDED.reason, created_at = now()
         RETURNING {MUTE_COLS}"
    ))
    .bind(input.server_id)
    .bind(&input.category)
    .bind(duration)
    .bind(input.reason.unwrap_or_default().trim())
    .bind(&subject)
    .fetch_one(&st.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(mute)))
}

/// Unmute.
pub async fn delete(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<StatusCode> {
    let r = sqlx::query("DELETE FROM mutes WHERE id = $1").bind(id).execute(&st.pool).await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound("mute not found".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}
