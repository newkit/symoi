use super::{ApiJson, CurrentUser};
use crate::{
    db,
    error::{AppError, AppResult},
    kinds::{self, TaskKind, TaskKindInfo},
    models::{LastRun, Targets, Task, TaskInput, TaskRow},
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
    let Some(playbook) = kind.playbook_file() else {
        let why = if kind == TaskKind::Custom { "has no built-in playbook (it is stored with each task)" } else { "runs inside the backend – there is no playbook" };
        return Err(AppError::NotFound(format!("{} {why}", kind.label())));
    };
    let file = st.config.playbook_dir.join(&playbook);
    let content = tokio::fs::read_to_string(&file)
        .await
        .map_err(|e| anyhow::anyhow!("cannot read playbook {}: {e}", file.display()))?;
    let path = file.canonicalize().unwrap_or(file).to_string_lossy().into_owned();
    Ok(Json(PlaybookSource { kind, playbook, path, content }))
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
            all_servers: r.all_servers,
            server_ids: r.server_ids,
            group_ids: r.group_ids,
            excluded_server_ids: r.excluded_server_ids,
            playbook: r.playbook,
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
    targets: Targets,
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
    let dedup = |v: &Option<Vec<i64>>| {
        let mut v = v.clone().unwrap_or_default();
        v.sort_unstable();
        v.dedup();
        v
    };
    let server_ids = dedup(&input.server_ids);
    let group_ids = dedup(&input.group_ids);
    let all_servers = input.all_servers.unwrap_or(server_ids.is_empty() && group_ids.is_empty());
    let excluded_server_ids: Vec<i64> = dedup(&input.excluded_server_ids).into_iter().filter(|s| !server_ids.contains(s)).collect();
    Ok(Validated { kind, params, targets: Targets { all_servers, server_ids, group_ids, excluded_server_ids } })
}

/// Maximum size of a task's own playbook.
const MAX_PLAYBOOK_BYTES: usize = 256 * 1024;

fn same_text(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.replace("\r\n", "\n").lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string();
    norm(a) == norm(b)
}

/// The playbook to store: `None` = the built-in one (also when the text is an
/// unchanged copy of it, so the task keeps getting updates); otherwise the
/// syntax-checked text.
pub(crate) async fn resolve_playbook(st: &AppState, kind: TaskKind, input: Option<&str>) -> AppResult<Option<String>> {
    let text = input.map(str::to_string).filter(|t| !t.trim().is_empty());
    let Some(text) = text else {
        if kind == TaskKind::Custom {
            return Err(AppError::BadRequest("the playbook is empty – a custom task needs a playbook".into()));
        }
        return Ok(None);
    };
    if let Some(file) = kind.playbook_file() {
        let builtin = tokio::fs::read_to_string(st.config.playbook_dir.join(&file)).await.unwrap_or_default();
        if same_text(&builtin, &text) {
            return Ok(None);
        }
    } else if kind != TaskKind::Custom {
        return Err(AppError::BadRequest(format!("{} runs inside the backend – it has no playbook", kind.label())));
    }
    if !st.config.custom_playbooks {
        return Err(AppError::BadRequest("editing playbooks is disabled on this installation (backend.custom_playbooks)".into()));
    }
    if text.len() > MAX_PLAYBOOK_BYTES {
        return Err(AppError::BadRequest(format!("the playbook is larger than {} KiB", MAX_PLAYBOOK_BYTES / 1024)));
    }
    st.executor.syntax_check(&text).await.map_err(|e| AppError::BadRequest(format!("playbook syntax error: {e}")))?;
    Ok(Some(text))
}

#[derive(Deserialize)]
pub struct CheckBody {
    content: String,
}

/// POST /api/playbooks/check – syntax check of a playbook text (runs nothing).
pub async fn check_playbook(State(st): State<AppState>, ApiJson(b): ApiJson<CheckBody>) -> AppResult<Json<Value>> {
    if b.content.trim().is_empty() {
        return Ok(Json(json!({ "ok": false, "message": "the playbook is empty" })));
    }
    if b.content.len() > MAX_PLAYBOOK_BYTES {
        return Ok(Json(json!({ "ok": false, "message": format!("larger than {} KiB", MAX_PLAYBOOK_BYTES / 1024) })));
    }
    Ok(Json(match st.executor.syntax_check(&b.content).await {
        Ok(()) => json!({ "ok": true, "message": "Syntax OK" }),
        Err(e) => json!({ "ok": false, "message": e }),
    }))
}

async fn check_targets(st: &AppState, t: &Targets) -> AppResult<()> {
    if !t.group_ids.is_empty() {
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM server_groups WHERE id = ANY($1)")
            .bind(&t.group_ids)
            .fetch_one(&st.pool)
            .await?;
        if n != t.group_ids.len() as i64 {
            return Err(AppError::BadRequest("unknown group in group_ids".into()));
        }
    }
    for (ids, field) in [(&t.server_ids, "server_ids"), (&t.excluded_server_ids, "excluded_server_ids")] {
        if ids.is_empty() {
            continue;
        }
        let (n,): (i64,) =
            sqlx::query_as("SELECT count(*) FROM servers WHERE id = ANY($1)").bind(ids).fetch_one(&st.pool).await?;
        if n != ids.len() as i64 {
            return Err(AppError::BadRequest(format!("unknown server in {field}")));
        }
    }
    Ok(())
}

pub async fn create(
    State(st): State<AppState>,
    ApiJson(input): ApiJson<TaskInput>,
) -> AppResult<(StatusCode, Json<Task>)> {
    let v = validate(&input)?;
    check_targets(&st, &v.targets).await?;
    let playbook = resolve_playbook(&st, v.kind, input.playbook.as_deref()).await?;
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO tasks (name, kind, description, parameters, server_ids, periodic, interval_seconds, enabled, group_ids,
                            all_servers, excluded_server_ids, playbook)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) RETURNING id",
    )
    .bind(input.name.trim())
    .bind(v.kind.as_str())
    .bind(input.description.clone().unwrap_or_default())
    .bind(v.params)
    .bind(&v.targets.server_ids)
    .bind(input.periodic.unwrap_or(true))
    .bind(input.interval_seconds)
    .bind(input.enabled.unwrap_or(true))
    .bind(&v.targets.group_ids)
    .bind(v.targets.all_servers)
    .bind(&v.targets.excluded_server_ids)
    .bind(playbook)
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
    check_targets(&st, &v.targets).await?;
    let playbook = resolve_playbook(&st, v.kind, input.playbook.as_deref()).await?;
    let r = sqlx::query(
        "UPDATE tasks SET name = $2, kind = $3, description = $4, parameters = $5, server_ids = $6,
                periodic = $7, interval_seconds = $8, enabled = $9, group_ids = $10, all_servers = $11,
                excluded_server_ids = $12, playbook = $13, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(input.name.trim())
    .bind(v.kind.as_str())
    .bind(input.description.clone().unwrap_or_default())
    .bind(v.params)
    .bind(&v.targets.server_ids)
    .bind(input.periodic.unwrap_or(true))
    .bind(input.interval_seconds)
    .bind(input.enabled.unwrap_or(true))
    .bind(&v.targets.group_ids)
    .bind(v.targets.all_servers)
    .bind(&v.targets.excluded_server_ids)
    .bind(playbook)
    .execute(&st.pool)
    .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound("task not found".into()));
    }
    Ok(Json(one(&st, id).await?))
}

#[derive(Deserialize)]
pub struct ServerTaskBody {
    /// whether the task should run on the server
    runs: bool,
}

/// PUT /api/servers/:server_id/tasks/:task_id – make a task run (or not run)
/// on one server. Changes the task's targets the same way the task dialog
/// does (see `Targets::set_server`); returns the updated task.
pub async fn set_server(
    State(st): State<AppState>,
    Path((server_id, task_id)): Path<(i64, i64)>,
    ApiJson(body): ApiJson<ServerTaskBody>,
) -> AppResult<Json<Task>> {
    let server = db::server_row(&st.pool, server_id).await?.ok_or_else(|| AppError::NotFound("server not found".into()))?;
    let mut tx = st.pool.begin().await?;
    let row: Option<TaskRow> = sqlx::query_as(&format!("SELECT {} FROM tasks WHERE id = $1 FOR UPDATE", db::TASK_COLS))
        .bind(task_id)
        .fetch_optional(&mut *tx)
        .await?;
    let row = row.ok_or_else(|| AppError::NotFound("task not found".into()))?;
    let mut t = row.targets();
    t.set_server(server.id, &server.group_ids, body.runs);
    sqlx::query("UPDATE tasks SET server_ids = $2, excluded_server_ids = $3, updated_at = now() WHERE id = $1")
        .bind(task_id)
        .bind(&t.server_ids)
        .bind(&t.excluded_server_ids)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(one(&st, task_id).await?))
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
    /// per-run parameter overrides, see groups::RunBody
    overrides: Option<serde_json::Map<String, Value>>,
}

pub async fn run(State(st): State<AppState>, axum::Extension(user): axum::Extension<CurrentUser>, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    let body: RunBody = if body.iter().all(u8::is_ascii_whitespace) {
        RunBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| AppError::BadRequest(format!("invalid body: {e}")))?
    };
    let task = db::task_row(&st.pool, id).await?.ok_or_else(|| AppError::NotFound("task not found".into()))?;
    let task = super::groups::apply_overrides(vec![task], body.overrides.as_ref())?.pop().expect("one task");
    let servers = db::server_rows(&st.pool).await?;
    let targets: Vec<_> = match body.server_id {
        Some(sid) => {
            let s = servers
                .into_iter()
                .find(|s| s.id == sid)
                .ok_or_else(|| AppError::NotFound("server not found".into()))?;
            if !task.applies_to(&s) {
                return Err(AppError::BadRequest("task is not assigned to this server".into()));
            }
            if !task.supported_by(&s) {
                return Err(AppError::BadRequest(task.unsupported_message(&s)));
            }
            vec![s]
        }
        None => servers.into_iter().filter(|s| s.enabled && task.runs_on(s)).collect(),
    };
    let queued = targets.into_iter().filter(|s| st.executor.spawn_by(task.clone(), s.clone(), Some(user.username.clone()))).count();
    Ok(Json(json!({ "queued": queued })))
}
