//! Read-only endpoints: status, results, packages, logs, runs.

use crate::{
    db,
    error::{AppError, AppResult},
    kinds::TaskKind,
    models::{LogFile, LogFileDetail, Mute, ResultPoint, Server, ServerRow, TaskRun, TaskRunDetail},
    settings,
    status::{Issue, StatusColor, Summary},
    AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize)]
pub struct ServerStatus {
    server: Server,
    status: StatusColor,
    issues: Vec<Issue>,
    last_contact: Option<DateTime<Utc>>,
    summary: Summary,
    mutes: Vec<Mute>,
}

#[derive(Serialize)]
pub struct ServerStatusDetail {
    #[serde(flatten)]
    base: ServerStatus,
    latest: BTreeMap<TaskKind, ResultPoint>,
    /// latest result per custom task
    custom: Vec<db::CustomResult>,
}

async fn load_server(st: &AppState, id: i64) -> AppResult<ServerRow> {
    db::server_row(&st.pool, id).await?.ok_or_else(|| AppError::NotFound("server not found".into()))
}

pub async fn status_all(State(st): State<AppState>) -> AppResult<Json<Vec<ServerStatus>>> {
    let s = settings::load(&st.pool).await?;
    let rows = db::server_rows(&st.pool).await?;
    let data = db::servers_status(&st.pool, &s, &rows).await?;
    let out = rows
        .into_iter()
        .zip(data)
        .map(|(row, d)| ServerStatus {
            server: row.into(),
            status: d.evaluation.status,
            issues: d.evaluation.issues,
            last_contact: d.last_contact,
            summary: d.evaluation.summary,
            mutes: d.mutes,
        })
        .collect();
    Ok(Json(out))
}

pub async fn server_status(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<ServerStatusDetail>> {
    let row = load_server(&st, id).await?;
    let s = settings::load(&st.pool).await?;
    let d = db::server_status(&st.pool, &s, &row).await?;
    Ok(Json(ServerStatusDetail {
        base: ServerStatus {
            server: row.into(),
            status: d.evaluation.status,
            issues: d.evaluation.issues,
            last_contact: d.last_contact,
            summary: d.evaluation.summary,
            mutes: d.mutes,
        },
        latest: d.latest.into_iter().collect(),
        custom: d.custom,
    }))
}

#[derive(Deserialize)]
pub struct ResultsQuery {
    kind: String,
    limit: Option<i64>,
    since: Option<DateTime<Utc>>,
}

pub async fn results(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<ResultsQuery>,
) -> AppResult<Json<Vec<ResultPoint>>> {
    load_server(&st, id).await?;
    let kind: TaskKind = q.kind.parse().map_err(AppError::BadRequest)?;
    let limit = q.limit.unwrap_or(200).clamp(1, 20_000);
    // newest N (optionally since a point in time), returned oldest first;
    // package lists are reduced to their count (use /packages for the list)
    let rows: Vec<ResultPoint> = sqlx::query_as(
        "SELECT * FROM (
            SELECT id, collected_at,
                   CASE WHEN kind = 'packages' THEN jsonb_build_object('count', data->'count') ELSE data END AS data
            FROM results
            WHERE server_id = $1 AND kind = $2 AND ($3::timestamptz IS NULL OR collected_at >= $3)
            ORDER BY collected_at DESC LIMIT $4) x
         ORDER BY collected_at ASC",
    )
    .bind(id)
    .bind(kind.as_str())
    .bind(q.since)
    .bind(limit)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

pub async fn packages(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Option<ResultPoint>>> {
    load_server(&st, id).await?;
    let row = sqlx::query_as(
        "SELECT id, collected_at, data FROM results WHERE server_id = $1 AND kind = 'packages'
         ORDER BY collected_at DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&st.pool)
    .await?;
    Ok(Json(row))
}

#[derive(Deserialize)]
pub struct LogsQuery {
    latest: Option<bool>,
}

const LOG_COLS: &str = "id, server_id, path, collected_at, size_bytes, truncated, error_count, warning_count";

pub async fn server_logs(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<LogsQuery>,
) -> AppResult<Json<Vec<LogFile>>> {
    load_server(&st, id).await?;
    let sql = if q.latest.unwrap_or(true) {
        format!(
            "SELECT * FROM (SELECT DISTINCT ON (path) {LOG_COLS} FROM log_files WHERE server_id = $1
                            ORDER BY path, collected_at DESC) x ORDER BY path"
        )
    } else {
        format!("SELECT {LOG_COLS} FROM log_files WHERE server_id = $1 ORDER BY collected_at DESC, path LIMIT 500")
    };
    Ok(Json(sqlx::query_as(&sql).bind(id).fetch_all(&st.pool).await?))
}

pub async fn log_file(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<LogFileDetail>> {
    let row = sqlx::query_as(&format!("SELECT {LOG_COLS}, findings, content FROM log_files WHERE id = $1"))
        .bind(id)
        .fetch_optional(&st.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("log file not found".into()))?;
    Ok(Json(row))
}

#[derive(Deserialize)]
pub struct RunsQuery {
    server_id: Option<i64>,
    task_id: Option<i64>,
    limit: Option<i64>,
}

const RUN_SELECT: &str = "SELECT r.id, r.task_id, t.name AS task_name, r.server_id, s.name AS server_name, r.kind,
        r.status, r.error, r.started_at, r.finished_at, r.duration_ms, r.triggered_by
     FROM task_runs r JOIN tasks t ON t.id = r.task_id JOIN servers s ON s.id = r.server_id";

pub async fn runs(State(st): State<AppState>, Query(q): Query<RunsQuery>) -> AppResult<Json<Vec<TaskRun>>> {
    let rows = sqlx::query_as(&format!(
        "{RUN_SELECT}
         WHERE ($1::bigint IS NULL OR r.server_id = $1) AND ($2::bigint IS NULL OR r.task_id = $2)
         ORDER BY r.started_at DESC LIMIT $3"
    ))
    .bind(q.server_id)
    .bind(q.task_id)
    .bind(q.limit.unwrap_or(50).clamp(1, 1000))
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(rows))
}

pub async fn run(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<TaskRunDetail>> {
    let sql = RUN_SELECT.replacen("r.duration_ms", "r.duration_ms, r.output", 1);
    let row = sqlx::query_as(&format!("{sql} WHERE r.id = $1"))
        .bind(id)
        .fetch_optional(&st.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("run not found".into()))?;
    Ok(Json(row))
}
