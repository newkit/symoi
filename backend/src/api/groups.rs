use super::{ApiJson, CurrentUser};
use crate::{
    db,
    error::{AppError, AppResult},
    kinds::{TaskGroup, TaskKind},
    models::{Group, GroupInput, ServerRow, TaskRow},
    AppState,
};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;

const GROUP_SELECT: &str = "SELECT g.id, g.name, g.description, g.created_at, g.updated_at,
        COALESCE(array_agg(m.server_id ORDER BY m.server_id) FILTER (WHERE m.server_id IS NOT NULL), '{}'::bigint[]) AS server_ids
     FROM server_groups g LEFT JOIN server_group_members m ON m.group_id = g.id";

async fn load(pool: &PgPool, id: i64) -> AppResult<Group> {
    sqlx::query_as(&format!("{GROUP_SELECT} WHERE g.id = $1 GROUP BY g.id"))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| AppError::NotFound("group not found".into()))
}

pub async fn list(State(st): State<AppState>) -> AppResult<Json<Vec<Group>>> {
    Ok(Json(sqlx::query_as(&format!("{GROUP_SELECT} GROUP BY g.id ORDER BY g.name")).fetch_all(&st.pool).await?))
}

pub async fn get(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Group>> {
    Ok(Json(load(&st.pool, id).await?))
}

async fn check_members(pool: &PgPool, ids: Option<&[i64]>) -> AppResult<Option<Vec<i64>>> {
    let Some(ids) = ids else { return Ok(None) };
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if !ids.is_empty() {
        let (n,): (i64,) =
            sqlx::query_as("SELECT count(*) FROM servers WHERE id = ANY($1)").bind(&ids).fetch_one(pool).await?;
        if n != ids.len() as i64 {
            return Err(AppError::BadRequest("unknown server in server_ids".into()));
        }
    }
    Ok(Some(ids))
}

async fn set_members(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, group_id: i64, members: &[i64]) -> AppResult<()> {
    sqlx::query("DELETE FROM server_group_members WHERE group_id = $1").bind(group_id).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO server_group_members (group_id, server_id) SELECT $1, unnest($2::bigint[])")
        .bind(group_id)
        .bind(members)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub async fn create(State(st): State<AppState>, ApiJson(input): ApiJson<GroupInput>) -> AppResult<(StatusCode, Json<Group>)> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("name is required".into()));
    }
    let members = check_members(&st.pool, input.server_ids.as_deref()).await?;
    let mut tx = st.pool.begin().await?;
    let (id,): (i64,) = sqlx::query_as("INSERT INTO server_groups (name, description) VALUES ($1, $2) RETURNING id")
        .bind(name)
        .bind(input.description.as_deref().unwrap_or("").trim())
        .fetch_one(&mut *tx)
        .await?;
    if let Some(m) = members {
        set_members(&mut tx, id, &m).await?;
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(load(&st.pool, id).await?)))
}

pub async fn update(State(st): State<AppState>, Path(id): Path<i64>, ApiJson(input): ApiJson<GroupInput>) -> AppResult<Json<Group>> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("name is required".into()));
    }
    load(&st.pool, id).await?;
    let members = check_members(&st.pool, input.server_ids.as_deref()).await?;
    let mut tx = st.pool.begin().await?;
    sqlx::query("UPDATE server_groups SET name = $2, description = $3, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(name)
        .bind(input.description.as_deref().unwrap_or("").trim())
        .execute(&mut *tx)
        .await?;
    if let Some(m) = members {
        set_members(&mut tx, id, &m).await?;
    }
    tx.commit().await?;
    Ok(Json(load(&st.pool, id).await?))
}

pub async fn delete(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<StatusCode> {
    let r = sqlx::query("DELETE FROM server_groups WHERE id = $1").bind(id).execute(&st.pool).await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound("group not found".into()));
    }
    // drop the group from task targets
    sqlx::query("UPDATE tasks SET group_ids = array_remove(group_ids, $1) WHERE $1 = ANY(group_ids)")
        .bind(id)
        .execute(&st.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Running tasks on servers / groups
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
pub struct RunBody {
    /// Tasks to run; omitted = all enabled monitoring tasks (maintenance and
    /// analysis only run when selected explicitly).
    pub task_ids: Option<Vec<i64>>,
    /// Parameter values for this run only, e.g. {"check_only": false} from the
    /// run dialog; only keys a task kind allows per run (`run_overridable`).
    pub overrides: Option<serde_json::Map<String, Value>>,
}

/// Apply per-run parameter overrides to the selected tasks (copies; the
/// stored tasks are unchanged). A key no selected task accepts is rejected.
pub fn apply_overrides(tasks: Vec<TaskRow>, overrides: Option<&serde_json::Map<String, Value>>) -> AppResult<Vec<TaskRow>> {
    let Some(ov) = overrides.filter(|o| !o.is_empty()) else { return Ok(tasks) };
    let kinds: Vec<Option<TaskKind>> = tasks.iter().map(|t| t.kind.parse::<TaskKind>().ok()).collect();
    if let Some(k) = ov.keys().find(|k| !kinds.iter().flatten().any(|kind| kind.run_overridable().contains(&k.as_str()))) {
        return Err(AppError::BadRequest(format!("parameter '{k}' cannot be set for this run")));
    }
    tasks
        .into_iter()
        .zip(kinds)
        .map(|(mut t, kind)| {
            let Some(kind) = kind.filter(|k| !k.run_overridable().is_empty()) else { return Ok(t) };
            let mut params = match t.parameters.clone() {
                Value::Object(m) => m,
                _ => serde_json::Map::new(),
            };
            for (k, v) in ov.iter().filter(|(k, _)| kind.run_overridable().contains(&k.as_str())) {
                params.insert(k.clone(), v.clone());
            }
            t.parameters = kind.sanitize_params(&Value::Object(params)).map_err(AppError::BadRequest)?;
            Ok(t)
        })
        .collect()
}

pub fn parse_run_body(body: &Bytes) -> AppResult<RunBody> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(RunBody::default());
    }
    serde_json::from_slice(body).map_err(|e| AppError::BadRequest(format!("invalid body: {e}")))
}

fn is_monitoring(t: &TaskRow) -> bool {
    t.kind.parse::<TaskKind>().is_ok_and(|k| k.group() == TaskGroup::Monitoring)
}

/// Tasks to run on `servers`: the explicit selection (each task must apply to
/// and be supported by at least one of the servers) or, without selection,
/// the enabled monitoring tasks.
pub fn select_tasks(tasks: &[TaskRow], task_ids: Option<&[i64]>, servers: &[ServerRow]) -> AppResult<Vec<TaskRow>> {
    match task_ids {
        None => Ok(tasks.iter().filter(|t| t.enabled && is_monitoring(t)).cloned().collect()),
        Some([]) => Err(AppError::BadRequest("no tasks selected".into())),
        Some(ids) => {
            let mut out: Vec<TaskRow> = Vec::new();
            for tid in ids {
                let t = tasks.iter().find(|t| t.id == *tid).ok_or_else(|| AppError::NotFound(format!("task {tid} not found")))?;
                if !servers.iter().any(|s| t.applies_to(s)) {
                    return Err(AppError::BadRequest(format!("task '{}' is not assigned to the selected server(s)", t.name)));
                }
                if !servers.iter().any(|s| t.runs_on(s)) {
                    let s = servers.iter().find(|s| t.applies_to(s)).expect("checked above");
                    return Err(AppError::BadRequest(if servers.len() == 1 {
                        t.unsupported_message(s)
                    } else {
                        format!("none of the selected servers supports '{}'", t.name)
                    }));
                }
                if !out.iter().any(|o| o.id == t.id) {
                    out.push(t.clone());
                }
            }
            Ok(out)
        }
    }
}

/// Queue the tasks on the servers where they apply and are supported;
/// returns the number of runs.
pub fn queue(st: &AppState, tasks: &[TaskRow], servers: &[ServerRow], by: &CurrentUser) -> usize {
    let mut queued = 0;
    for s in servers {
        for t in tasks.iter().filter(|t| t.runs_on(s)) {
            if st.executor.spawn_by(t.clone(), s.clone(), Some(by.username.clone())) {
                queued += 1;
            }
        }
    }
    queued
}

pub async fn run(State(st): State<AppState>, axum::Extension(user): axum::Extension<CurrentUser>, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    let body = parse_run_body(&body)?;
    let group = load(&st.pool, id).await?;
    let servers: Vec<ServerRow> = db::server_rows(&st.pool)
        .await?
        .into_iter()
        .filter(|s| s.enabled && group.server_ids.contains(&s.id))
        .collect();
    if servers.is_empty() {
        return Err(AppError::BadRequest("the group has no enabled servers".into()));
    }
    let tasks = db::task_rows(&st.pool).await?;
    let selected = select_tasks(&tasks, body.task_ids.as_deref(), &servers)?;
    let selected = apply_overrides(selected, body.overrides.as_ref())?;
    let queued = queue(&st, &selected, &servers, &user);
    Ok(Json(json!({ "queued": queued, "servers": servers.len() })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn task(id: i64, kind: &str, parameters: Value) -> TaskRow {
        TaskRow {
            id,
            name: format!("{kind} task"),
            kind: kind.into(),
            description: String::new(),
            parameters,
            server_ids: vec![],
            group_ids: vec![],
            periodic: false,
            interval_seconds: None,
            enabled: true,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            all_servers: true,
            excluded_server_ids: vec![],
            playbook: None,
        }
    }

    fn ov(v: Value) -> serde_json::Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    fn stored_upgrade() -> TaskRow {
        let params = TaskKind::ReleaseUpgrade.sanitize_params(&json!({"min_free_gb": 10})).unwrap();
        task(1, "release_upgrade", params)
    }

    #[test]
    fn no_overrides_keep_the_tasks() {
        let tasks = vec![stored_upgrade(), task(2, "cpu", json!({}))];
        let params = |ts: Vec<TaskRow>| ts.into_iter().map(|t| (t.id, t.parameters)).collect::<Vec<_>>();
        assert_eq!(params(apply_overrides(tasks.clone(), None).unwrap()), params(tasks.clone()));
        assert_eq!(params(apply_overrides(tasks.clone(), Some(&ov(json!({})))).unwrap()), params(tasks), "empty object = no overrides");
    }

    #[test]
    fn check_only_switched_off_for_this_run() {
        let tasks = vec![stored_upgrade(), task(2, "cpu", json!({}))];
        let out = apply_overrides(tasks, Some(&ov(json!({"check_only": false})))).unwrap();
        assert_eq!(out[0].parameters["check_only"], false);
        assert_eq!(out[0].parameters["min_free_gb"], 10, "stored parameters are kept");
        assert_eq!(out[1].parameters, json!({}), "tasks without the parameter are untouched");
    }

    #[test]
    fn overrides_are_validated() {
        // not run-overridable (only check_only is)
        let err = apply_overrides(vec![stored_upgrade()], Some(&ov(json!({"min_free_gb": 1})))).unwrap_err();
        assert!(err.to_string().contains("min_free_gb"), "{err}");
        // no selected task accepts it
        let err = apply_overrides(vec![task(2, "cpu", json!({}))], Some(&ov(json!({"check_only": false})))).unwrap_err();
        assert!(err.to_string().contains("check_only"), "{err}");
        // wrong type
        assert!(apply_overrides(vec![stored_upgrade()], Some(&ov(json!({"check_only": "maybe"})))).is_err());
        // injected ansible variables never pass
        assert!(apply_overrides(vec![stored_upgrade()], Some(&ov(json!({"ansible_become_pass": "x"})))).is_err());
    }
}
