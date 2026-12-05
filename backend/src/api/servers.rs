use super::{ApiJson, CurrentUser};
use crate::{
    db,
    error::{AppError, AppResult},
    models::{Server, ServerInput, ServerRow},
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

pub async fn list(State(st): State<AppState>) -> AppResult<Json<Vec<Server>>> {
    Ok(Json(db::server_rows(&st.pool).await?.into_iter().map(Server::from).collect()))
}

async fn load(st: &AppState, id: i64) -> AppResult<ServerRow> {
    db::server_row(&st.pool, id).await?.ok_or_else(|| AppError::NotFound("server not found".into()))
}

pub async fn get(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Server>> {
    Ok(Json(load(&st, id).await?.into()))
}

/// Capabilities from the input, sorted and deduplicated (`None` = keep).
fn caps(input: &ServerInput) -> Option<Vec<String>> {
    input.capabilities.as_ref().map(|c| {
        // switch / snmp are derived from the device type and SNMP settings
        let mut c: Vec<String> = c.iter().filter(|x| !crate::models::DERIVED_CAPABILITIES.contains(&x.as_str())).cloned().collect();
        c.sort();
        c.dedup();
        c
    })
}

/// SNMP settings after applying the input (omitted = unchanged); switches
/// need SNMP (the only way Symoi talks to them so far).
fn device_snmp(input: &ServerInput, device_type: &str, existing: Option<&ServerRow>) -> AppResult<Option<crate::snmp::SnmpConfig>> {
    let stored = existing.and_then(|e| e.snmp.as_ref()).map(|s| &s.0);
    let snmp = match &input.snmp {
        Some(i) => crate::snmp::merge(stored, i).map_err(AppError::BadRequest)?,
        None => stored.cloned(),
    };
    if device_type == "switch" && snmp.is_none() {
        return Err(AppError::BadRequest("a switch needs SNMP access (enable SNMP for the device)".into()));
    }
    Ok(snmp)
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

/// Validate group ids (deduplicated); `None` = leave membership unchanged.
async fn check_groups(st: &AppState, ids: Option<&[i64]>) -> AppResult<Option<Vec<i64>>> {
    let Some(ids) = ids else { return Ok(None) };
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if !ids.is_empty() {
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM server_groups WHERE id = ANY($1)")
            .bind(&ids)
            .fetch_one(&st.pool)
            .await?;
        if n != ids.len() as i64 {
            return Err(AppError::BadRequest("unknown group in group_ids".into()));
        }
    }
    Ok(Some(ids))
}

async fn set_groups(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, server_id: i64, groups: &[i64]) -> AppResult<()> {
    sqlx::query("DELETE FROM server_group_members WHERE server_id = $1").bind(server_id).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO server_group_members (group_id, server_id) SELECT unnest($1::bigint[]), $2")
        .bind(groups)
        .bind(server_id)
        .execute(&mut **tx)
        .await?;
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
    let device_type = input.device_type_or(None);
    let snmp = device_snmp(&input, &device_type, None)?;
    if device_type == "server" && input.auth_method == "password" && password.is_none() {
        return Err(AppError::BadRequest("password is required for password authentication".into()));
    }
    let groups = check_groups(&st, input.group_ids.as_deref()).await?;
    let mut tx = st.pool.begin().await?;
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO servers (name, hostname, port, username, auth_method, password, ssh_key_id,
                              use_become, enabled, description, capabilities, device_type, platform, snmp)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14) RETURNING id",
    )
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
    .bind(caps(&input))
    .bind(&device_type)
    .bind(input.platform.clone().unwrap_or_default())
    .bind(snmp.map(sqlx::types::Json))
    .fetch_one(&mut *tx)
    .await?;
    if let Some(g) = groups {
        set_groups(&mut tx, id, &g).await?;
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(load(&st, id).await?.into())))
}

pub async fn update(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    ApiJson(input): ApiJson<ServerInput>,
) -> AppResult<Json<Server>> {
    let existing = load(&st, id).await?;
    check_key(&st, &input).await?;
    // empty / missing password keeps the stored one
    let password = non_empty(&input.password).or(existing.password.clone());
    let device_type = input.device_type_or(Some(&existing.device_type));
    let snmp = device_snmp(&input, &device_type, Some(&existing))?;
    if device_type == "server" && input.auth_method == "password" && password.is_none() {
        return Err(AppError::BadRequest("password is required for password authentication".into()));
    }
    let groups = check_groups(&st, input.group_ids.as_deref()).await?;
    let mut tx = st.pool.begin().await?;
    sqlx::query(
        "UPDATE servers SET name = $2, hostname = $3, port = $4, username = $5, auth_method = $6,
                password = $7, ssh_key_id = $8, use_become = $9, enabled = $10, description = $11,
                capabilities = COALESCE($12, capabilities), device_type = $13, platform = COALESCE($14, platform),
                snmp = $15, updated_at = now()
         WHERE id = $1",
    )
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
    .bind(caps(&input))
    .bind(&device_type)
    .bind(input.platform.clone())
    .bind(snmp.map(sqlx::types::Json))
    .execute(&mut *tx)
    .await?;
    if let Some(g) = groups {
        set_groups(&mut tx, id, &g).await?;
    }
    tx.commit().await?;
    Ok(Json(load(&st, id).await?.into()))
}

pub async fn delete(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<StatusCode> {
    let r = sqlx::query("DELETE FROM servers WHERE id = $1").bind(id).execute(&st.pool).await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound("server not found".into()));
    }
    // drop the server from explicit task target and exclusion lists
    sqlx::query(
        "UPDATE tasks SET server_ids = array_remove(server_ids, $1), excluded_server_ids = array_remove(excluded_server_ids, $1)
         WHERE $1 = ANY(server_ids) OR $1 = ANY(excluded_server_ids)",
    )
        .bind(id)
        .execute(&st.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ProbeInput {
    #[serde(flatten)]
    server: ServerInput,
    /// editing an existing server: use its stored password if none is given
    server_id: Option<i64>,
}

/// POST /api/servers/probe – connect with the (unsaved) dialog values, run the
/// OS information playbook once and return the detected capabilities.
/// Nothing is stored.
pub async fn probe(State(st): State<AppState>, ApiJson(input): ApiJson<ProbeInput>) -> AppResult<Json<Value>> {
    // the name is not needed to connect
    let mut i = input.server.clone();
    if i.name.trim().is_empty() {
        i.name = i.hostname.clone();
    }
    let i = &i;
    check_key(&st, i).await?;
    let stored = match input.server_id {
        Some(id) => load(&st, id).await?.password,
        None => None,
    };
    let password = non_empty(&i.password).or(stored);
    if i.auth_method == "password" && password.is_none() {
        return Err(AppError::BadRequest("password is required for password authentication".into()));
    }
    let row = ServerRow {
        id: input.server_id.unwrap_or(0),
        name: i.name.clone(),
        hostname: i.hostname.trim().to_string(),
        port: i.port.unwrap_or(22),
        username: i.username.trim().to_string(),
        auth_method: i.auth_method.clone(),
        password,
        ssh_key_id: if i.auth_method == "key" { i.ssh_key_id } else { None },
        use_become: i.use_become.unwrap_or(false),
        enabled: true,
        description: String::new(),
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
        group_ids: vec![],
        capabilities: None,
        device_type: "server".into(),
        platform: String::new(),
        snmp: None,
    };
    let target = db::target_for(&st.pool, &row).await?;
    Ok(Json(match st.executor.probe(&target).await {
        Ok(os) => json!({
            "success": true,
            "message": format!("{} {} ({})", os.distribution, os.version, os.hostname),
            "os": format!("{} {}", os.distribution, os.version).trim().to_string(),
            "hostname": os.hostname,
            "capabilities": os.capabilities,
        }),
        Err(e) => json!({ "success": false, "message": e, "capabilities": null }),
    }))
}

pub async fn test(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Value>> {
    let server = load(&st, id).await?;
    let target = db::target_for(&st.pool, &server).await?;
    // switches: SNMP only; servers: SSH, plus SNMP when configured
    let (success, message) = if server.device_type == "switch" {
        st.executor.test_snmp(&target).await
    } else {
        let (ok, msg) = st.executor.test_connection(&target).await;
        match server.snmp.is_some() {
            true => {
                let (sok, smsg) = st.executor.test_snmp(&target).await;
                (ok && sok, format!("SSH: {msg} · {smsg}"))
            }
            false => (ok, msg),
        }
    };
    Ok(Json(json!({ "success": success, "message": message })))
}

/// Run tasks on this server: the selection in `task_ids`, or all enabled
/// monitoring tasks (maintenance and analysis only run when selected).
pub async fn run_all(State(st): State<AppState>, axum::Extension(user): axum::Extension<CurrentUser>, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    let body = super::groups::parse_run_body(&body)?;
    let server = load(&st, id).await?;
    let tasks = db::task_rows(&st.pool).await?;
    let servers = [server];
    let selected = super::groups::select_tasks(&tasks, body.task_ids.as_deref(), &servers)?;
    let selected = super::groups::apply_overrides(selected, body.overrides.as_ref())?;
    let queued = super::groups::queue(&st, &selected, &servers, &user);
    Ok(Json(json!({ "queued": queued })))
}
