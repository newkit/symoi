//! Shared database helpers.

use crate::{
    ansible::Target,
    kinds::TaskKind,
    models::{Mute, ResultPoint, ServerRow, TaskRow},
    settings::Settings,
    status::{self, Evaluation, StatusInput},
};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;
use std::collections::{HashMap, HashSet};

/// Server rows including their group memberships.
pub const SERVER_SELECT: &str = "SELECT s.id, s.name, s.hostname, s.port, s.username, s.auth_method, s.password, \
        s.ssh_key_id, s.use_become, s.enabled, s.description, s.created_at, s.updated_at, \
        COALESCE((SELECT array_agg(m.group_id ORDER BY m.group_id) FROM server_group_members m \
                  WHERE m.server_id = s.id), '{}'::bigint[]) AS group_ids, \
        CASE WHEN s.device_type = 'switch' \
             THEN ARRAY['switch'] || CASE WHEN s.snmp IS NULL THEN '{}'::text[] ELSE ARRAY['snmp'] END \
                                 || CASE WHEN s.username = '' THEN '{}'::text[] ELSE ARRAY['ssh'] END \
             WHEN s.capabilities IS NULL OR s.snmp IS NULL THEN s.capabilities \
             ELSE array_append(s.capabilities, 'snmp') END AS capabilities, \
        s.device_type, s.platform, s.snmp \
     FROM servers s";
pub const TASK_COLS: &str = "id, name, kind, description, parameters, server_ids, group_ids, periodic, interval_seconds, \
                             enabled, created_at, updated_at, all_servers, excluded_server_ids, playbook";

pub async fn server_row(pool: &PgPool, id: i64) -> sqlx::Result<Option<ServerRow>> {
    sqlx::query_as(&format!("{SERVER_SELECT} WHERE s.id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn server_rows(pool: &PgPool) -> sqlx::Result<Vec<ServerRow>> {
    sqlx::query_as(&format!("{SERVER_SELECT} ORDER BY s.name")).fetch_all(pool).await
}

pub async fn task_row(pool: &PgPool, id: i64) -> sqlx::Result<Option<TaskRow>> {
    sqlx::query_as(&format!("SELECT {TASK_COLS} FROM tasks WHERE id = $1")).bind(id).fetch_optional(pool).await
}

pub async fn task_rows(pool: &PgPool) -> sqlx::Result<Vec<TaskRow>> {
    sqlx::query_as(&format!("SELECT {TASK_COLS} FROM tasks ORDER BY name")).fetch_all(pool).await
}

/// Build the ansible connection target for a server (loads the private key).
pub async fn target_for(pool: &PgPool, s: &ServerRow) -> anyhow::Result<Target> {
    let private_key = match (s.auth_method.as_str(), s.ssh_key_id) {
        ("key", Some(key_id)) => {
            let row: Option<(String,)> = sqlx::query_as("SELECT private_key FROM ssh_keys WHERE id = $1")
                .bind(key_id)
                .fetch_optional(pool)
                .await?;
            Some(row.ok_or_else(|| anyhow::anyhow!("SSH key {key_id} not found"))?.0)
        }
        ("key", None) => anyhow::bail!("server uses key authentication but has no SSH key"),
        _ => None,
    };
    Ok(Target {
        host: s.hostname.clone(),
        port: u16::try_from(s.port).unwrap_or(22),
        user: s.username.clone(),
        password: if s.auth_method == "password" { s.password.clone() } else { None },
        private_key,
        use_become: s.use_become,
        become_password: if s.use_become { s.password.clone() } else { None },
        connection: None,
        snmp: match &s.snmp {
            Some(c) => Some(crate::snmp::resolve(&c.0, &s.hostname, &crate::snmp::load_defaults(pool).await?)),
            None => None,
        },
    })
}

/// Kinds that existed before seeding was tracked per kind (versions <= 0.0.8,
/// which only stored the flag `seeded`).
const LEGACY_SEEDED: [TaskKind; 9] = [
    TaskKind::Cpu,
    TaskKind::Memory,
    TaskKind::IoPressure,
    TaskKind::Disk,
    TaskKind::Network,
    TaskKind::OsInfo,
    TaskKind::Packages,
    TaskKind::Updates,
    TaskKind::Logs,
];

/// Create one default task per kind. Kinds added in later versions are seeded
/// once on existing installations as well; deleted tasks are not recreated.
/// Seeded kinds are tracked in the setting `seeded_kinds`.
pub async fn seed_default_tasks(pool: &PgPool) -> anyhow::Result<()> {
    let tracked: Option<(Value,)> = sqlx::query_as("SELECT value FROM settings WHERE key = 'seeded_kinds'")
        .fetch_optional(pool)
        .await?;
    let legacy: Option<(Value,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = 'seeded'").fetch_optional(pool).await?;
    let mut done: Vec<String> = match (&tracked, &legacy) {
        (Some((v,)), _) => serde_json::from_value(v.clone()).unwrap_or_default(),
        (None, Some(_)) => LEGACY_SEEDED.iter().map(|k| k.as_str().to_string()).collect(),
        (None, None) => Vec::new(),
    };
    let todo: Vec<TaskKind> =
        TaskKind::ALL.into_iter().filter(|k| k.seeded() && !done.iter().any(|d| d == k.as_str())).collect();
    if todo.is_empty() && tracked.is_some() {
        return Ok(());
    }

    let mut tx = pool.begin().await?;
    for kind in &todo {
        let params = kind.sanitize_params(&Value::Null).map_err(anyhow::Error::msg)?;
        sqlx::query(
            "INSERT INTO tasks (name, kind, description, parameters, interval_seconds, periodic, all_servers)
             VALUES ($1, $2, $3, $4, $5, $6, true) ON CONFLICT (name) DO NOTHING",
        )
        .bind(kind.label())
        .bind(kind.as_str())
        .bind(kind.description())
        .bind(params)
        .bind(kind.seed_interval())
        .bind(kind.seed_periodic())
        .execute(&mut *tx)
        .await?;
        done.push(kind.as_str().to_string());
    }
    for (key, value) in [("seeded_kinds", serde_json::json!(done)), ("seeded", serde_json::json!(true))] {
        sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value")
            .bind(key)
            .bind(value)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    if !todo.is_empty() {
        tracing::info!("seeded default tasks: {}", todo.iter().map(TaskKind::as_str).collect::<Vec<_>>().join(", "));
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct LatestRow {
    server_id: i64,
    kind: String,
    id: i64,
    collected_at: DateTime<Utc>,
    data: Value,
}

#[derive(sqlx::FromRow)]
struct LatestRunRow {
    server_id: i64,
    kind: String,
    status: String,
    unreachable: bool,
    error: Option<String>,
    finished_at: Option<DateTime<Utc>>,
    task_id: i64,
    task_name: Option<String>,
}

#[derive(sqlx::FromRow)]
struct CustomRow {
    server_id: i64,
    #[sqlx(flatten)]
    result: CustomResult,
}

/// Latest result of one custom task on a server.
#[derive(Debug, Clone, serde::Serialize, sqlx::FromRow)]
pub struct CustomResult {
    pub task_id: i64,
    pub task_name: String,
    pub id: i64,
    pub collected_at: DateTime<Utc>,
    pub data: Value,
}

pub struct ServerStatusData {
    pub evaluation: Evaluation,
    pub last_contact: Option<DateTime<Utc>>,
    pub latest: HashMap<TaskKind, ResultPoint>,
    pub mutes: Vec<Mute>,
    /// latest result per custom task that runs on the server
    pub custom: Vec<CustomResult>,
}

pub const MUTE_COLS: &str = "id, server_id, category, subject, muted_until, reason, created_at";

/// Mutes that have not expired yet.
pub async fn active_mutes(pool: &PgPool, server_id: Option<i64>) -> sqlx::Result<Vec<Mute>> {
    sqlx::query_as(&format!(
        "SELECT {MUTE_COLS} FROM mutes
         WHERE (muted_until IS NULL OR muted_until > now()) AND ($1::bigint IS NULL OR server_id = $1)
         ORDER BY server_id, category, subject"
    ))
    .bind(server_id)
    .fetch_all(pool)
    .await
}

/// Status of one server – see [`servers_status`].
pub async fn server_status(pool: &PgPool, settings: &Settings, s: &ServerRow) -> sqlx::Result<ServerStatusData> {
    Ok(servers_status(pool, settings, std::slice::from_ref(s)).await?.pop().expect("one result per server"))
}

/// Latest result per kind (packages reduced to `{count}`), latest run per
/// kind and last successful contact => status evaluation, for several
/// servers at once (same order as `servers`).
///
/// Every "latest" is one index lookup per (server, kind) – `LATERAL …
/// ORDER BY … LIMIT 1` – instead of `DISTINCT ON` over a server's whole
/// history: the cost no longer grows with the retention period (30 days of
/// history took > 1 s per server). A fixed number of queries for all servers.
pub async fn servers_status(pool: &PgPool, settings: &Settings, servers: &[ServerRow]) -> sqlx::Result<Vec<ServerStatusData>> {
    let ids: Vec<i64> = servers.iter().map(|s| s.id).collect();
    let kinds: Vec<&str> = TaskKind::ALL.iter().filter(|k| **k != TaskKind::Custom).map(TaskKind::as_str).collect();
    let tasks = task_rows(pool).await?;
    let custom_ids: Vec<i64> = tasks.iter().filter(|t| t.kind == "custom").map(|t| t.id).collect();

    let latest_rows: Vec<LatestRow> = sqlx::query_as(
        "SELECT s.id AS server_id, k.kind, r.id, r.collected_at,
                CASE WHEN k.kind = 'packages' THEN jsonb_build_object('count', r.data->'count') ELSE r.data END AS data
         FROM unnest($1::bigint[]) s(id) CROSS JOIN unnest($2::text[]) k(kind)
         CROSS JOIN LATERAL (SELECT id, collected_at, data FROM results
                             WHERE server_id = s.id AND kind = k.kind ORDER BY collected_at DESC LIMIT 1) r",
    )
    .bind(&ids)
    .bind(&kinds)
    .fetch_all(pool)
    .await?;

    // one row per kind – and per task for custom playbooks
    let run_rows: Vec<LatestRunRow> = sqlx::query_as(
        "SELECT s.id AS server_id, k.kind, r.status, r.unreachable, r.error, r.finished_at, r.task_id, t.name AS task_name
         FROM unnest($1::bigint[]) s(id) CROSS JOIN unnest($2::text[]) k(kind)
         CROSS JOIN LATERAL (SELECT status, unreachable, error, finished_at, task_id FROM task_runs
                             WHERE server_id = s.id AND kind = k.kind AND status <> 'running'
                             ORDER BY started_at DESC LIMIT 1) r
         LEFT JOIN tasks t ON t.id = r.task_id
         UNION ALL
         SELECT s.id, 'custom', r.status, r.unreachable, r.error, r.finished_at, c.id, t.name
         FROM unnest($1::bigint[]) s(id) CROSS JOIN unnest($3::bigint[]) c(id)
         CROSS JOIN LATERAL (SELECT status, unreachable, error, finished_at FROM task_runs
                             WHERE task_id = c.id AND server_id = s.id AND status <> 'running'
                             ORDER BY started_at DESC LIMIT 1) r
         JOIN tasks t ON t.id = c.id",
    )
    .bind(&ids)
    .bind(&kinds)
    .bind(&custom_ids)
    .fetch_all(pool)
    .await?;

    let contacts: Vec<(i64, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT s.id, (SELECT max(finished_at) FROM task_runs WHERE server_id = s.id AND status = 'success')
         FROM unnest($1::bigint[]) s(id)",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await?;

    let custom_rows: Vec<CustomRow> = sqlx::query_as(
        "SELECT s.id AS server_id, c.id AS task_id, t.name AS task_name, r.id, r.collected_at, r.data
         FROM unnest($1::bigint[]) s(id) CROSS JOIN unnest($2::bigint[]) c(id)
         CROSS JOIN LATERAL (SELECT id, collected_at, data FROM results
                             WHERE server_id = s.id AND kind = 'custom' AND task_id = c.id
                             ORDER BY collected_at DESC LIMIT 1) r
         JOIN tasks t ON t.id = c.id
         ORDER BY c.id",
    )
    .bind(&ids)
    .bind(&custom_ids)
    .fetch_all(pool)
    .await?;

    let all_mutes = active_mutes(pool, None).await?;

    let mut latest_by: HashMap<i64, Vec<LatestRow>> = HashMap::new();
    for r in latest_rows {
        latest_by.entry(r.server_id).or_default().push(r);
    }
    let mut runs_by: HashMap<i64, Vec<LatestRunRow>> = HashMap::new();
    for r in run_rows {
        runs_by.entry(r.server_id).or_default().push(r);
    }
    let contact_by: HashMap<i64, Option<DateTime<Utc>>> = contacts.into_iter().collect();
    let mut custom_by: HashMap<i64, Vec<CustomResult>> = HashMap::new();
    for r in custom_rows {
        custom_by.entry(r.server_id).or_default().push(r.result);
    }
    let mut mutes_by: HashMap<i64, Vec<Mute>> = HashMap::new();
    for m in all_mutes {
        mutes_by.entry(m.server_id).or_default().push(m);
    }

    let now = Utc::now();
    Ok(servers
        .iter()
        .map(|s| {
            evaluate_server(
                settings,
                s,
                now,
                &tasks,
                latest_by.remove(&s.id).unwrap_or_default(),
                runs_by.remove(&s.id).unwrap_or_default(),
                contact_by.get(&s.id).copied().flatten(),
                custom_by.remove(&s.id).unwrap_or_default(),
                mutes_by.remove(&s.id).unwrap_or_default(),
            )
        })
        .collect())
}

#[allow(clippy::too_many_arguments)]
fn evaluate_server(
    settings: &Settings,
    s: &ServerRow,
    now: DateTime<Utc>,
    tasks: &[TaskRow],
    rows: Vec<LatestRow>,
    runs: Vec<LatestRunRow>,
    last_contact: Option<DateTime<Utc>>,
    custom: Vec<CustomResult>,
    mutes: Vec<Mute>,
) -> ServerStatusData {
    let mut latest = HashMap::new();
    for r in rows {
        if let Ok(k) = r.kind.parse::<TaskKind>() {
            latest.insert(k, ResultPoint { id: r.id, collected_at: r.collected_at, data: r.data });
        }
    }

    // The most recent finished run decides whether the server is unreachable right now.
    let newest = runs.iter().filter(|r| r.finished_at.is_some()).max_by_key(|r| r.finished_at);
    let unreachable = newest
        .filter(|r| r.status == "failed" && r.unreachable)
        .map(|r| r.error.clone().unwrap_or_else(|| "unreachable".into()));
    // custom tasks that still run on this server
    let custom_tasks: Vec<&TaskRow> = tasks.iter().filter(|t| t.kind == "custom" && t.runs_on(s)).collect();
    let failed_custom: HashSet<i64> = runs
        .iter()
        .filter(|r| r.kind == "custom" && r.status == "failed" && !r.unreachable)
        .map(|r| r.task_id)
        .collect();
    let failed_runs: Vec<(TaskKind, String)> = runs
        .iter()
        .filter(|r| r.status == "failed" && !r.unreachable)
        .filter(|r| r.kind != "custom" || custom_tasks.iter().any(|t| t.id == r.task_id))
        .filter_map(|r| {
            let err = r.error.clone().unwrap_or_default();
            let err = match (&r.task_name, r.kind.as_str()) {
                (Some(n), "custom") => format!("{n}: {err}"),
                _ => err,
            };
            Some((r.kind.parse::<TaskKind>().ok()?, err))
        })
        // a capability the server no longer has (e.g. nginx removed): its old
        // failures and data do not count
        .filter(|(k, _)| s.capabilities.is_none() || k.supported_by(s.capabilities.as_deref()))
        .collect();

    // Data of a kind whose most recent run failed is outdated: it is still
    // returned for display, but must not drive the status (the failure itself
    // is reported as an issue).
    let muted: HashSet<(String, String)> = mutes.iter().map(|m| (m.category.clone(), m.subject.clone())).collect();

    let custom: Vec<CustomResult> = custom.into_iter().filter(|c| custom_tasks.iter().any(|t| t.id == c.task_id)).collect();
    let custom_status: Vec<(String, Value)> =
        custom.iter().filter(|c| !failed_custom.contains(&c.task_id)).map(|c| (c.task_name.clone(), c.data.clone())).collect();

    let data: HashMap<TaskKind, Value> = latest
        .iter()
        .filter(|(k, _)| !failed_runs.iter().any(|(f, _)| f == *k))
        .filter(|(k, _)| s.capabilities.is_none() || k.supported_by(s.capabilities.as_deref()))
        .map(|(k, v)| (*k, v.data.clone()))
        .collect();
    let evaluation = status::evaluate(
        settings,
        &StatusInput {
            enabled: s.enabled,
            now,
            last_contact,
            unreachable,
            failed_runs,
            latest: &data,
            muted: &muted,
            custom: &custom_status,
        },
    );
    latest.remove(&TaskKind::Custom); // per task in `custom`
    ServerStatusData { evaluation, last_contact, latest, mutes, custom }
}
