use super::ApiJson;
use crate::{
    db,
    error::{AppError, AppResult},
    kinds::{self, TaskKind, TaskKindInfo},
    models::{LastRun, Task, TaskInput, TaskRow},
    settings, AppState,
};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

pub async fn kinds() -> Json<Vec<TaskKindInfo>> {
    Json(kinds::kind_infos())
}

#[derive(Serialize)]
pub struct PlaybookSource {
    kind: TaskKind,
    playbook: String,
    path: String,
    content: String,
}

/// Read-only view of the playbook that implements a task kind. The kind is
/// parsed into the enum first, so only the known playbook files can be read.
pub async fn playbook(State(st): State<AppState>, Path(kind): Path<String>) -> AppResult<Json<PlaybookSource>> {
    let kind: TaskKind = kind.parse().map_err(AppError::NotFound)?;
    let file = st.config.playbook_dir.join(kind.playbook());
    let content = tokio::fs::read_to_string(&file)
        .await
        .map_err(|e| anyhow::anyhow!("cannot read playbook {}: {e}", file.display()))?;
    let path = file.canonicalize().unwrap_or(file).to_string_lossy().into_owned();
    Ok(Json(PlaybookSource { kind, playbook: kind.playbook(), path, content }))
}

async fn to_api(st: &AppState, rows: Vec<TaskRow>) -> AppResult<Vec<Task>> {
    let s = settings::load(&st.pool).await?;
    let last: Vec<(i64, DateTime<Utc>, String)> = sqlx::query_as(
        "SELECT DISTINCT ON (task_id) task_id, started_at, status FROM task_runs ORDER BY task_id, started_at DESC",
    )
    .fetch_all(&st.pool)
    .await?;
    let last: HashMap<i64, LastRun> =
        last.into_iter().map(|(id, started_at, status)| (id, LastRun { started_at, status })).collect();
    Ok(rows
        .into_iter()
        .map(|r| Task {
            effective_interval_seconds: r.interval_seconds.unwrap_or(s.default_interval_seconds),
            last_run: last.get(&r.id).cloned(),
            id: r.id,
            name: r.name,
            kind: r.kind,
            description: r.description,
            parameters: r.parameters,
            server_ids: r.server_ids,
            periodic: r.periodic,
            interval_seconds: r.interval_seconds,
            enabled: r.enabled,
            created_at: r.created_at,
            updated_at: r.updated_at,
        })
        .collect())
}

async fn one(st: &AppState, id: i64) -> AppResult<Task> {
    let row = db::task_row(&st.pool, id).await?.ok_or_else(|| AppError::NotFound("task not found".into()))?;
    Ok(to_api(st, vec![row]).await?.remove(0))
}

pub async fn list(State(st): State<AppState>) -> AppResult<Json<Vec<Task>>> {
    let rows = db::task_rows(&st.pool).await?;
    Ok(Json(to_api(&st, rows).await?))
}

pub async fn get(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Task>> {
    Ok(Json(one(&st, id).await?))
}

struct Validated {
    kind: TaskKind,
    params: Value,
    server_ids: Vec<i64>,
}

fn validate(input: &TaskInput) -> AppResult<Validated> {
    if input.name.trim().is_empty() {
        return Err(AppError::BadRequest("name is required".into()));
    }
    let kind: TaskKind = input.kind.parse().map_err(AppError::BadRequest)?;
    let params =
        kind.sanitize_params(input.parameters.as_ref().unwrap_or(&Value::Null)).map_err(AppError::BadRequest)?;
    if let Some(i) = input.interval_seconds {
        if i < 30 {
            return Err(AppError::BadRequest("interval_seconds must be at least 30".into()));
        }
    }
    let mut server_ids = input.server_ids.clone().unwrap_or_default();
    server_ids.sort_unstable();
    server_ids.dedup();
    Ok(Validated { kind, params, server_ids })
}

pub async fn create(
    State(st): State<AppState>,
    ApiJson(input): ApiJson<TaskInput>,
) -> AppResult<(StatusCode, Json<Task>)> {
    let v = validate(&input)?;
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO tasks (name, kind, description, parameters, server_ids, periodic, interval_seconds, enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
    )
    .bind(input.name.trim())
    .bind(v.kind.as_str())
    .bind(input.description.clone().unwrap_or_default())
    .bind(v.params)
    .bind(v.server_ids)
    .bind(input.periodic.unwrap_or(true))
    .bind(input.interval_seconds)
    .bind(input.enabled.unwrap_or(true))
    .fetch_one(&st.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(one(&st, id).await?)))
}

pub async fn update(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    ApiJson(input): ApiJson<TaskInput>,
) -> AppResult<Json<Task>> {
    let v = validate(&input)?;
    let r = sqlx::query(
        "UPDATE tasks SET name = $2, kind = $3, description = $4, parameters = $5, server_ids = $6,
                periodic = $7, interval_seconds = $8, enabled = $9, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(input.name.trim())
    .bind(v.kind.as_str())
    .bind(input.description.clone().unwrap_or_default())
    .bind(v.params)
    .bind(v.server_ids)
    .bind(input.periodic.unwrap_or(true))
    .bind(input.interval_seconds)
    .bind(input.enabled.unwrap_or(true))
    .execute(&st.pool)
    .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound("task not found".into()));
    }
    Ok(Json(one(&st, id).await?))
}

pub async fn delete(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<StatusCode> {
    let r = sqlx::query("DELETE FROM tasks WHERE id = $1").bind(id).execute(&st.pool).await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound("task not found".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
struct RunBody {
    server_id: Option<i64>,
}

pub async fn run(State(st): State<AppState>, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    let body: RunBody = if body.iter().all(u8::is_ascii_whitespace) {
        RunBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| AppError::BadRequest(format!("invalid body: {e}")))?
    };
    let task = db::task_row(&st.pool, id).await?.ok_or_else(|| AppError::NotFound("task not found".into()))?;
    let servers = db::server_rows(&st.pool).await?;
    let targets: Vec<_> = match body.server_id {
        Some(sid) => {
            let s = servers
                .into_iter()
                .find(|s| s.id == sid)
                .ok_or_else(|| AppError::NotFound("server not found".into()))?;
            if !task.applies_to(sid) {
                return Err(AppError::BadRequest("task is not assigned to this server".into()));
            }
            vec![s]
        }
        None => servers.into_iter().filter(|s| s.enabled && task.applies_to(s.id)).collect(),
    };
    let queued = targets.into_iter().filter(|s| st.executor.spawn(task.clone(), s.clone())).count();
    Ok(Json(json!({ "queued": queued })))
}
