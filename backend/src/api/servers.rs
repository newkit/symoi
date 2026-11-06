use super::ApiJson;
use crate::{
    db::{self, SERVER_COLS},
    error::{AppError, AppResult},
    models::{Server, ServerInput, ServerRow},
    AppState,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde_json::{json, Value};

pub async fn list(State(st): State<AppState>) -> AppResult<Json<Vec<Server>>> {
    Ok(Json(db::server_rows(&st.pool).await?.into_iter().map(Server::from).collect()))
}

async fn load(st: &AppState, id: i64) -> AppResult<ServerRow> {
    db::server_row(&st.pool, id).await?.ok_or_else(|| AppError::NotFound("server not found".into()))
}

pub async fn get(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Server>> {
    Ok(Json(load(&st, id).await?.into()))
}

async fn check_key(st: &AppState, input: &ServerInput) -> AppResult<()> {
    input.validate().map_err(AppError::BadRequest)?;
    if let (true, Some(k)) = (input.auth_method == "key", input.ssh_key_id) {
        let exists: Option<(i64,)> =
            sqlx::query_as("SELECT id FROM ssh_keys WHERE id = $1").bind(k).fetch_optional(&st.pool).await?;
        if exists.is_none() {
            return Err(AppError::BadRequest("selected SSH key does not exist".into()));
        }
    }
    Ok(())
}

fn non_empty(p: &Option<String>) -> Option<String> {
    p.clone().filter(|p| !p.is_empty())
}

pub async fn create(
    State(st): State<AppState>,
    ApiJson(input): ApiJson<ServerInput>,
) -> AppResult<(StatusCode, Json<Server>)> {
    check_key(&st, &input).await?;
    let password = non_empty(&input.password);
    if input.auth_method == "password" && password.is_none() {
        return Err(AppError::BadRequest("password is required for password authentication".into()));
    }
    let row: ServerRow = sqlx::query_as(&format!(
        "INSERT INTO servers (name, hostname, port, username, auth_method, password, ssh_key_id,
                              use_become, enabled, description)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING {SERVER_COLS}"
    ))
    .bind(input.name.trim())
    .bind(input.hostname.trim())
    .bind(input.port.unwrap_or(22))
    .bind(input.username.trim())
    .bind(&input.auth_method)
    .bind(password)
    .bind(if input.auth_method == "key" { input.ssh_key_id } else { None })
    .bind(input.use_become.unwrap_or(false))
    .bind(input.enabled.unwrap_or(true))
    .bind(input.description.clone().unwrap_or_default())
    .fetch_one(&st.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

pub async fn update(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    ApiJson(input): ApiJson<ServerInput>,
) -> AppResult<Json<Server>> {
    let existing = load(&st, id).await?;
    check_key(&st, &input).await?;
    // empty / missing password keeps the stored one
    let password = non_empty(&input.password).or(existing.password);
    if input.auth_method == "password" && password.is_none() {
        return Err(AppError::BadRequest("password is required for password authentication".into()));
    }
    let row: ServerRow = sqlx::query_as(&format!(
        "UPDATE servers SET name = $2, hostname = $3, port = $4, username = $5, auth_method = $6,
                password = $7, ssh_key_id = $8, use_become = $9, enabled = $10, description = $11,
                updated_at = now()
         WHERE id = $1 RETURNING {SERVER_COLS}"
    ))
    .bind(id)
    .bind(input.name.trim())
    .bind(input.hostname.trim())
    .bind(input.port.unwrap_or(22))
    .bind(input.username.trim())
    .bind(&input.auth_method)
    .bind(password)
    .bind(if input.auth_method == "key" { input.ssh_key_id } else { None })
    .bind(input.use_become.unwrap_or(false))
    .bind(input.enabled.unwrap_or(true))
    .bind(input.description.clone().unwrap_or_default())
    .fetch_one(&st.pool)
    .await?;
    Ok(Json(row.into()))
}

pub async fn delete(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<StatusCode> {
    let r = sqlx::query("DELETE FROM servers WHERE id = $1").bind(id).execute(&st.pool).await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound("server not found".into()));
    }
    // drop the server from explicit task target lists
    sqlx::query("UPDATE tasks SET server_ids = array_remove(server_ids, $1) WHERE $1 = ANY(server_ids)")
        .bind(id)
        .execute(&st.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn test(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Value>> {
    let server = load(&st, id).await?;
    let target = db::target_for(&st.pool, &server).await?;
    let (success, message) = st.executor.test_connection(&target).await;
    Ok(Json(json!({ "success": success, "message": message })))
}

pub async fn run_all(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Value>> {
    let server = load(&st, id).await?;
    let tasks = db::task_rows(&st.pool).await?;
    let queued = tasks
        .into_iter()
        .filter(|t| t.enabled && t.applies_to(server.id))
        .filter(|t| st.executor.spawn(t.clone(), server.clone()))
        .count();
    Ok(Json(json!({ "queued": queued })))
}
