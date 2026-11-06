use super::ApiJson;
use crate::{
    error::{AppError, AppResult},
    models::{SshKey, SshKeyGenerate, SshKeyImport},
    sshkeys::{self, KeyMaterial},
    AppState,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use sqlx::PgPool;

const KEY_SELECT: &str = "SELECT k.id, k.name, k.key_type, k.public_key, k.fingerprint, k.created_at,
        (SELECT count(*) FROM servers s WHERE s.ssh_key_id = k.id) AS used_by
     FROM ssh_keys k";

pub async fn list(State(st): State<AppState>) -> AppResult<Json<Vec<SshKey>>> {
    let keys = sqlx::query_as(&format!("{KEY_SELECT} ORDER BY k.name")).fetch_all(&st.pool).await?;
    Ok(Json(keys))
}

async fn insert(pool: &PgPool, name: &str, k: KeyMaterial) -> AppResult<(StatusCode, Json<SshKey>)> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("name is required".into()));
    }
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO ssh_keys (name, key_type, public_key, private_key, fingerprint)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(name)
    .bind(&k.key_type)
    .bind(&k.public_key)
    .bind(&k.private_key)
    .bind(&k.fingerprint)
    .fetch_one(pool)
    .await?;
    let key = sqlx::query_as(&format!("{KEY_SELECT} WHERE k.id = $1")).bind(id).fetch_one(pool).await?;
    Ok((StatusCode::CREATED, Json(key)))
}

pub async fn import(
    State(st): State<AppState>,
    ApiJson(input): ApiJson<SshKeyImport>,
) -> AppResult<(StatusCode, Json<SshKey>)> {
    let k = sshkeys::import(&input.private_key, input.public_key.as_deref())
        .await
        .map_err(|e| AppError::BadRequest(format!("{e:#}")))?;
    insert(&st.pool, &input.name, k).await
}

pub async fn generate(
    State(st): State<AppState>,
    ApiJson(input): ApiJson<SshKeyGenerate>,
) -> AppResult<(StatusCode, Json<SshKey>)> {
    let comment = input.comment.as_deref().filter(|c| !c.trim().is_empty()).unwrap_or(&input.name);
    let k = sshkeys::generate(&input.key_type, comment).await.map_err(|e| AppError::BadRequest(format!("{e:#}")))?;
    insert(&st.pool, &input.name, k).await
}

pub async fn delete(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<StatusCode> {
    let (used,): (i64,) = sqlx::query_as("SELECT count(*) FROM servers WHERE ssh_key_id = $1")
        .bind(id)
        .fetch_one(&st.pool)
        .await?;
    if used > 0 {
        return Err(AppError::Conflict(format!("key is used by {used} server(s)")));
    }
    let r = sqlx::query("DELETE FROM ssh_keys WHERE id = $1").bind(id).execute(&st.pool).await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound("SSH key not found".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}
