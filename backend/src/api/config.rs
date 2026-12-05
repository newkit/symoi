//! Export / import of the whole configuration: settings, LLM settings, SSH
//! keys, server groups, servers, tasks, mutes and network analysis
//! preferences. Collected data (results, runs, logs) is not part of it.
//!
//! Objects reference each other by name (not by database id), so a file can
//! be imported into another installation. Import modes:
//! * `merge`   – create or update by name, keep everything else;
//! * `replace` – afterwards the configuration equals the file: objects not in
//!   the file are deleted (deleting a server also deletes its collected data).
//!
//! Everything is validated like in the dialogs and applied in one
//! transaction; `dry_run` reports what would change and rolls back.

use super::ApiJson;
use crate::{
    capture,
    error::{AppError, AppResult},
    kinds::TaskKind,
    llm::{self, LlmSettings},
    models::ServerInput,
    settings::{self, Settings},
    sshkeys, AppState,
};
use axum::{
    extract::{Query, State},
    http::header,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Postgres, Transaction};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const FORMAT: &str = "symoi-config";
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigFile {
    pub format: String,
    pub format_version: u32,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub exported_at: Option<DateTime<Utc>>,
    /// passwords, private keys and the LLM API key are included
    #[serde(default)]
    pub includes_secrets: bool,
    /// omitted = unchanged on import
    #[serde(default)]
    pub settings: Option<Settings>,
    #[serde(default)]
    pub llm: Option<LlmSettings>,
    /// global SNMP default community (only in exports with secrets)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snmp_default: Option<crate::snmp::SnmpDefaults>,
    #[serde(default)]
    pub ssh_keys: Vec<KeyEntry>,
    #[serde(default)]
    pub groups: Vec<GroupEntry>,
    #[serde(default)]
    pub servers: Vec<ServerEntry>,
    #[serde(default)]
    pub tasks: Vec<TaskEntry>,
    #[serde(default)]
    pub mutes: Vec<MuteEntry>,
    #[serde(default)]
    pub net_analysis: Vec<NetPrefsEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyEntry {
    pub name: String,
    pub public_key: String,
    /// None in exports without secrets
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupEntry {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerEntry {
    pub name: String,
    pub hostname: String,
    #[serde(default = "default_port")]
    pub port: i32,
    pub username: String,
    pub auth_method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// name of the SSH key
    #[serde(default)]
    pub ssh_key: Option<String>,
    #[serde(default)]
    pub use_become: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub description: String,
    /// group names
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub capabilities: Option<Vec<String>>,
    /// server / switch
    #[serde(default = "default_device_type")]
    pub device_type: String,
    #[serde(default)]
    pub platform: String,
    /// SNMP access (secrets only in exports with secrets)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snmp: Option<crate::snmp::SnmpConfig>,
}

fn default_device_type() -> String {
    "server".into()
}

/// Secrets of `file` that are missing are taken from `stored` (imports
/// without secrets keep what is stored).
fn snmp_with_stored_secrets(file: &crate::snmp::SnmpConfig, stored: Option<&crate::snmp::SnmpConfig>) -> crate::snmp::SnmpConfig {
    let mut c = file.clone();
    if let Some(st) = stored {
        c.community = c.community.or_else(|| st.community.clone());
        c.auth_password = c.auth_password.or_else(|| st.auth_password.clone());
        c.priv_password = c.priv_password.or_else(|| st.priv_password.clone());
    }
    c
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskEntry {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub parameters: Value,
    #[serde(default)]
    pub all_servers: bool,
    /// server / group names
    #[serde(default)]
    pub servers: Vec<String>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub excluded_servers: Vec<String>,
    /// own playbook; None = built-in
    #[serde(default)]
    pub playbook: Option<String>,
    #[serde(default = "yes")]
    pub periodic: bool,
    #[serde(default)]
    pub interval_seconds: Option<i32>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MuteEntry {
    pub server: String,
    pub category: String,
    /// one entry of the category; "" (or missing in older files) = the whole category
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subject: String,
    /// None = indefinitely
    #[serde(default)]
    pub muted_until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetPrefsEntry {
    pub server: String,
    #[serde(default)]
    pub filter: String,
    #[serde(default)]
    pub interface: String,
    #[serde(default = "auto")]
    pub tool: String,
}

fn default_port() -> i32 {
    22
}
fn yes() -> bool {
    true
}
fn auto() -> String {
    "auto".into()
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ExportQuery {
    /// include passwords, private keys and the LLM API key (default true)
    secrets: Option<bool>,
}

pub async fn build_export(st: &AppState, secrets: bool) -> AppResult<ConfigFile> {
    let pool = &st.pool;
    let keys: Vec<(i64, String, String, String)> =
        sqlx::query_as("SELECT id, name, public_key, private_key FROM ssh_keys ORDER BY name").fetch_all(pool).await?;
    let key_name: HashMap<i64, String> = keys.iter().map(|(id, n, ..)| (*id, n.clone())).collect();
    let groups: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT id, name, description FROM server_groups ORDER BY name").fetch_all(pool).await?;
    let group_name: HashMap<i64, String> = groups.iter().map(|(id, n, _)| (*id, n.clone())).collect();
    let servers = crate::db::server_rows(pool).await?;
    let server_name: HashMap<i64, String> = servers.iter().map(|s| (s.id, s.name.clone())).collect();
    let names = |ids: &[i64], map: &HashMap<i64, String>| -> Vec<String> {
        let mut v: Vec<String> = ids.iter().filter_map(|i| map.get(i).cloned()).collect();
        v.sort();
        v
    };

    let mut llm = llm::load(pool).await?;
    if !secrets {
        llm.api_key.clear();
    }
    let tasks = crate::db::task_rows(pool).await?;
    let mutes: Vec<(i64, String, String, Option<DateTime<Utc>>, String)> = sqlx::query_as(
        "SELECT server_id, category, subject, muted_until, reason FROM mutes
         WHERE muted_until IS NULL OR muted_until > now() ORDER BY server_id, category, subject",
    )
    .fetch_all(pool)
    .await?;
    let prefs: Vec<(i64, String, String, String)> =
        sqlx::query_as("SELECT server_id, filter, interface, tool FROM net_analysis_prefs ORDER BY server_id")
            .fetch_all(pool)
            .await?;

    Ok(ConfigFile {
        format: FORMAT.into(),
        format_version: FORMAT_VERSION,
        app_version: env!("CARGO_PKG_VERSION").into(),
        exported_at: Some(Utc::now()),
        includes_secrets: secrets,
        settings: Some(settings::load(pool).await?),
        snmp_default: if secrets { Some(crate::snmp::load_defaults(pool).await?) } else { None },
        llm: Some(llm),
        ssh_keys: keys
            .iter()
            .map(|(_, name, public_key, private_key)| KeyEntry {
                name: name.clone(),
                public_key: public_key.clone(),
                private_key: secrets.then(|| private_key.clone()),
            })
            .collect(),
        groups: groups.iter().map(|(_, name, description)| GroupEntry { name: name.clone(), description: description.clone() }).collect(),
        servers: servers
            .iter()
            .map(|s| ServerEntry {
                name: s.name.clone(),
                hostname: s.hostname.clone(),
                port: s.port,
                username: s.username.clone(),
                auth_method: s.auth_method.clone(),
                password: if secrets { s.password.clone().filter(|p| !p.is_empty()) } else { None },
                ssh_key: s.ssh_key_id.and_then(|k| key_name.get(&k).cloned()),
                use_become: s.use_become,
                enabled: s.enabled,
                description: s.description.clone(),
                groups: names(&s.group_ids, &group_name),
                capabilities: s.capabilities.as_ref().filter(|_| s.device_type == "server").map(|c| {
                    c.iter().filter(|x| !crate::models::DERIVED_CAPABILITIES.contains(&x.as_str())).cloned().collect()
                }),
                device_type: s.device_type.clone(),
                platform: s.platform.clone(),
                snmp: s.snmp.as_ref().map(|c| {
                    let mut c = c.0.clone();
                    if !secrets {
                        (c.community, c.auth_password, c.priv_password) = (None, None, None);
                    }
                    c
                }),
            })
            .collect(),
        tasks: tasks
            .iter()
            .map(|t| TaskEntry {
                name: t.name.clone(),
                kind: t.kind.clone(),
                description: t.description.clone(),
                parameters: t.parameters.clone(),
                all_servers: t.all_servers,
                servers: names(&t.server_ids, &server_name),
                groups: names(&t.group_ids, &group_name),
                excluded_servers: names(&t.excluded_server_ids, &server_name),
                playbook: t.playbook.clone(),
                periodic: t.periodic,
                interval_seconds: t.interval_seconds,
                enabled: t.enabled,
            })
            .collect(),
        mutes: mutes
            .into_iter()
            .filter_map(|(sid, category, subject, muted_until, reason)| {
                Some(MuteEntry { server: server_name.get(&sid)?.clone(), category, subject, muted_until, reason })
            })
            .collect(),
        net_analysis: prefs
            .into_iter()
            .filter_map(|(sid, filter, interface, tool)| {
                Some(NetPrefsEntry { server: server_name.get(&sid)?.clone(), filter, interface, tool })
            })
            .collect(),
    })
}

/// GET /api/config/export?secrets=true|false – download as JSON file.
pub async fn export(State(st): State<AppState>, Query(q): Query<ExportQuery>) -> AppResult<impl IntoResponse> {
    let secrets = q.secrets.unwrap_or(true);
    let file = build_export(&st, secrets).await?;
    let name = format!(
        "symoi-config-{}{}.json",
        Utc::now().format("%Y%m%d-%H%M%S"),
        if secrets { "" } else { "-nosecrets" }
    );
    Ok((
        [
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        Json(file),
    ))
}

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Merge,
    Replace,
}

#[derive(Deserialize)]
pub struct ImportBody {
    pub config: ConfigFile,
    #[serde(default)]
    pub mode: Mode,
    /// validate and report the changes, change nothing
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct Counts {
    pub created: usize,
    pub updated: usize,
    pub deleted: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct ImportReport {
    pub dry_run: bool,
    pub mode: Mode,
    /// per object type: created / updated / deleted
    pub changes: BTreeMap<&'static str, Counts>,
    pub settings_changed: bool,
    pub llm_changed: bool,
    pub warnings: Vec<String>,
}

fn bad(msg: impl Into<String>) -> AppError {
    AppError::BadRequest(msg.into())
}

fn check_unique<'a>(what: &str, names: impl Iterator<Item = &'a str>) -> AppResult<()> {
    let mut seen = HashSet::new();
    for n in names {
        if n.trim().is_empty() {
            return Err(bad(format!("{what}: empty name")));
        }
        if !seen.insert(n) {
            return Err(bad(format!("{what} '{n}' appears twice")));
        }
    }
    Ok(())
}

/// Check the file on its own (format, names, references) before touching the database.
pub fn validate_file(c: &ConfigFile) -> AppResult<()> {
    if c.format != FORMAT {
        return Err(bad(format!("not a Symoi configuration file (format '{}')", c.format)));
    }
    if c.format_version > FORMAT_VERSION {
        return Err(bad(format!(
            "the file has format version {} – this Symoi only reads up to {FORMAT_VERSION} (update Symoi first)",
            c.format_version
        )));
    }
    check_unique("SSH key", c.ssh_keys.iter().map(|k| k.name.as_str()))?;
    check_unique("group", c.groups.iter().map(|g| g.name.as_str()))?;
    check_unique("server", c.servers.iter().map(|s| s.name.as_str()))?;
    check_unique("task", c.tasks.iter().map(|t| t.name.as_str()))?;
    if let Some(s) = &c.settings {
        s.validate().map_err(|e| bad(format!("settings: {e}")))?;
    }
    if let Some(l) = &c.llm {
        l.validate().map_err(|e| bad(format!("LLM settings: {e}")))?;
    }
    if let Some(com) = c.snmp_default.as_ref().and_then(|d| d.community.as_deref()) {
        crate::snmp::validate_community(com).map_err(|e| bad(format!("SNMP default: {e}")))?;
    }
    let groups: HashSet<&str> = c.groups.iter().map(|g| g.name.as_str()).collect();
    let keys: HashSet<&str> = c.ssh_keys.iter().map(|k| k.name.as_str()).collect();
    let servers: HashSet<&str> = c.servers.iter().map(|s| s.name.as_str()).collect();
    for s in &c.servers {
        let input = server_input(s, None);
        input.validate().map_err(|e| bad(format!("server '{}': {e}", s.name)))?;
        if s.auth_method == "key" && !s.ssh_key.as_deref().is_some_and(|k| keys.contains(k)) {
            return Err(bad(format!("server '{}': SSH key '{}' is not in the file", s.name, s.ssh_key.as_deref().unwrap_or(""))));
        }
        if let Some(g) = s.groups.iter().find(|g| !groups.contains(g.as_str())) {
            return Err(bad(format!("server '{}': group '{g}' is not in the file", s.name)));
        }
    }
    for t in &c.tasks {
        let kind: TaskKind = t.kind.parse().map_err(|e: String| bad(format!("task '{}': {e}", t.name)))?;
        kind.sanitize_params(&t.parameters).map_err(|e| bad(format!("task '{}': {e}", t.name)))?;
        if t.interval_seconds.is_some_and(|i| i < 30) {
            return Err(bad(format!("task '{}': interval_seconds must be at least 30", t.name)));
        }
        for s in t.servers.iter().chain(&t.excluded_servers) {
            if !servers.contains(s.as_str()) {
                return Err(bad(format!("task '{}': server '{s}' is not in the file", t.name)));
            }
        }
        if let Some(g) = t.groups.iter().find(|g| !groups.contains(g.as_str())) {
            return Err(bad(format!("task '{}': group '{g}' is not in the file", t.name)));
        }
    }
    for m in &c.mutes {
        if !servers.contains(m.server.as_str()) {
            return Err(bad(format!("mute: server '{}' is not in the file", m.server)));
        }
        if m.category.trim().is_empty() || m.category.len() > 64 {
            return Err(bad(format!("mute of '{}': invalid category", m.server)));
        }
        if m.subject.len() > 500 {
            return Err(bad(format!("mute of '{}': subject is too long", m.server)));
        }
    }
    for p in &c.net_analysis {
        if !servers.contains(p.server.as_str()) {
            return Err(bad(format!("network analysis: server '{}' is not in the file", p.server)));
        }
        capture::validate_filter(&p.filter)
            .and_then(|_| capture::validate_interface(&p.interface))
            .and_then(|_| capture::validate_tool(&p.tool))
            .map_err(|e| bad(format!("network analysis of '{}': {e}", p.server)))?;
    }
    Ok(())
}

fn server_input(s: &ServerEntry, ssh_key_id: Option<i64>) -> ServerInput {
    ServerInput {
        name: s.name.clone(),
        hostname: s.hostname.clone(),
        port: Some(s.port),
        username: s.username.clone(),
        auth_method: s.auth_method.clone(),
        password: s.password.clone(),
        ssh_key_id: if s.auth_method == "key" { ssh_key_id.or(Some(0)) } else { None },
        use_become: Some(s.use_become),
        enabled: Some(s.enabled),
        description: Some(s.description.clone()),
        group_ids: None,
        capabilities: s.capabilities.clone(),
        device_type: Some(s.device_type.clone()),
        platform: Some(s.platform.clone()),
        snmp: None,
    }
}

async fn ids_by_name(tx: &mut Transaction<'_, Postgres>, table: &str) -> sqlx::Result<HashMap<String, i64>> {
    let rows: Vec<(i64, String)> = sqlx::query_as(&format!("SELECT id, name FROM {table}")).fetch_all(&mut **tx).await?;
    Ok(rows.into_iter().map(|(id, n)| (n, id)).collect())
}

fn map_names(names: &[String], ids: &HashMap<String, i64>) -> Vec<i64> {
    let mut v: Vec<i64> = names.iter().filter_map(|n| ids.get(n).copied()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Apply the file inside `tx`.
pub async fn apply(st: &AppState, tx: &mut Transaction<'_, Postgres>, c: &ConfigFile, mode: Mode) -> AppResult<ImportReport> {
    let mut r = ImportReport { mode, ..Default::default() };
    let replace = mode == Mode::Replace;

    // ---- settings ----
    if let Some(s) = &c.settings {
        let old: Option<(Value,)> = sqlx::query_as("SELECT value FROM settings WHERE key = 'general'").fetch_optional(&mut **tx).await?;
        let new = serde_json::to_value(s).expect("settings serialize");
        // compare the effective values: a row written by an older version lacks
        // newer fields (they take their defaults) and must not count as changed
        let old: Settings = old.and_then(|o| serde_json::from_value(o.0).ok()).unwrap_or_default();
        r.settings_changed = &old != s;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('general', $1) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value")
            .bind(new)
            .execute(&mut **tx)
            .await?;
    }
    if let Some(d) = c.snmp_default.as_ref().filter(|d| d.community.is_some()) {
        sqlx::query("INSERT INTO settings (key, value) VALUES ('snmp_default', $1) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value")
            .bind(serde_json::to_value(d).map_err(|e| bad(e.to_string()))?)
            .execute(&mut **tx)
            .await?;
    }
    if let Some(l) = &c.llm {
        let old: Option<(Value,)> = sqlx::query_as("SELECT value FROM settings WHERE key = 'llm'").fetch_optional(&mut **tx).await?;
        let old: LlmSettings = old.and_then(|o| serde_json::from_value(o.0).ok()).unwrap_or_default();
        let mut l = l.clone();
        // a file without secrets keeps the stored key
        if l.api_key.is_empty() && !c.includes_secrets {
            l.api_key = old.api_key.clone();
        }
        r.llm_changed = l != old;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('llm', $1) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value")
            .bind(serde_json::to_value(&l).expect("llm serialize"))
            .execute(&mut **tx)
            .await?;
    }

    // ---- SSH keys ----
    let mut counts = Counts::default();
    let existing = ids_by_name(tx, "ssh_keys").await?;
    for k in &c.ssh_keys {
        match (existing.get(&k.name), &k.private_key) {
            (Some(id), Some(private)) => {
                let m = sshkeys::import(private, Some(&k.public_key)).await.map_err(|e| bad(format!("SSH key '{}': {e:#}", k.name)))?;
                let res = sqlx::query(
                    "UPDATE ssh_keys SET key_type = $2, public_key = $3, private_key = $4, fingerprint = $5
                     WHERE id = $1 AND (key_type, public_key, private_key, fingerprint) IS DISTINCT FROM ($2, $3, $4, $5)",
                )
                .bind(id)
                .bind(&m.key_type)
                .bind(&m.public_key)
                .bind(&m.private_key)
                .bind(&m.fingerprint)
                .execute(&mut **tx)
                .await?;
                counts.updated += res.rows_affected() as usize;
            }
            // no private key in the file: the stored key stays
            (Some(_), None) => {}
            (None, Some(private)) => {
                let m = sshkeys::import(private, Some(&k.public_key)).await.map_err(|e| bad(format!("SSH key '{}': {e:#}", k.name)))?;
                sqlx::query("INSERT INTO ssh_keys (name, key_type, public_key, private_key, fingerprint) VALUES ($1, $2, $3, $4, $5)")
                    .bind(&k.name)
                    .bind(&m.key_type)
                    .bind(&m.public_key)
                    .bind(&m.private_key)
                    .bind(&m.fingerprint)
                    .execute(&mut **tx)
                    .await?;
                counts.created += 1;
            }
            (None, None) => {
                return Err(bad(format!(
                    "SSH key '{}' does not exist here and the file has no private key (export with secrets)",
                    k.name
                )))
            }
        }
    }
    let key_ids = ids_by_name(tx, "ssh_keys").await?;

    // ---- groups ----
    let mut gcounts = Counts::default();
    let existing = ids_by_name(tx, "server_groups").await?;
    for g in &c.groups {
        if let Some(id) = existing.get(&g.name) {
            let res = sqlx::query("UPDATE server_groups SET description = $2, updated_at = now() WHERE id = $1 AND description <> $2")
                .bind(id)
                .bind(&g.description)
                .execute(&mut **tx)
                .await?;
            gcounts.updated += res.rows_affected() as usize;
        } else {
            sqlx::query("INSERT INTO server_groups (name, description) VALUES ($1, $2)")
                .bind(&g.name)
                .bind(&g.description)
                .execute(&mut **tx)
                .await?;
            gcounts.created += 1;
        }
    }
    let group_ids = ids_by_name(tx, "server_groups").await?;

    // ---- servers ----
    let mut scounts = Counts::default();
    type Snmp = Option<sqlx::types::Json<crate::snmp::SnmpConfig>>;
    let existing: HashMap<String, (i64, Option<String>)> =
        sqlx::query_as::<_, (i64, String, Option<String>)>("SELECT id, name, password FROM servers")
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(|(id, n, p)| (n, (id, p)))
            .collect();
    let stored_snmp: HashMap<String, Snmp> = sqlx::query_as::<_, (String, Snmp)>("SELECT name, snmp FROM servers")
        .fetch_all(&mut **tx)
        .await?
        .into_iter()
        .collect();
    for s in &c.servers {
        let key_id = s.ssh_key.as_ref().and_then(|k| key_ids.get(k).copied());
        let stored = existing.get(&s.name);
        // a file without secrets keeps the stored password
        let password = s.password.clone().filter(|p| !p.is_empty()).or_else(|| stored.and_then(|(_, p)| p.clone()));
        let ssh = s.device_type != "switch" || !s.username.trim().is_empty();
        if ssh && s.auth_method == "password" && password.is_none() {
            r.warnings.push(format!("server '{}' uses password authentication but has no password – set it in the server dialog", s.name));
        }
        let new_groups = map_names(&s.groups, &group_ids);
        let snmp = s.snmp.as_ref().map(|f| {
            sqlx::types::Json(snmp_with_stored_secrets(f, stored_snmp.get(&s.name).and_then(|x| x.as_ref()).map(|x| &x.0)))
        });
        if snmp.as_ref().is_some_and(|c| crate::snmp::validate(&c.0).is_err()) {
            r.warnings.push(format!("device '{}': the SNMP settings lack their secrets – set them in the device dialog", s.name));
        }
        let caps = s.capabilities.as_ref().map(|c| {
            c.iter().filter(|x| !crate::models::DERIVED_CAPABILITIES.contains(&x.as_str())).cloned().collect::<Vec<_>>()
        });
        let id = if let Some((id, _)) = stored {
            // only rows that really differ are written (and counted as updated)
            let res = sqlx::query(
                "UPDATE servers SET hostname = $2, port = $3, username = $4, auth_method = $5, password = $6, ssh_key_id = $7,
                        use_become = $8, enabled = $9, description = $10, capabilities = COALESCE($11, capabilities),
                        device_type = $12, platform = $13, snmp = $14, updated_at = now()
                 WHERE id = $1 AND (hostname, port, username, auth_method, password, ssh_key_id, use_become, enabled, description, capabilities,
                                    device_type, platform, snmp)
                       IS DISTINCT FROM ($2, $3, $4, $5, $6, $7, $8, $9, $10, COALESCE($11, capabilities), $12, $13, $14)",
            )
            .bind(id)
            .bind(&s.hostname)
            .bind(s.port)
            .bind(&s.username)
            .bind(&s.auth_method)
            .bind(&password)
            .bind(if s.auth_method == "key" { key_id } else { None })
            .bind(s.use_become)
            .bind(s.enabled)
            .bind(&s.description)
            .bind(&caps)
            .bind(&s.device_type)
            .bind(&s.platform)
            .bind(&snmp)
            .execute(&mut **tx)
            .await?;
            let (old_groups,): (Vec<i64>,) = sqlx::query_as(
                "SELECT COALESCE(array_agg(group_id ORDER BY group_id), '{}') FROM server_group_members WHERE server_id = $1",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
            if res.rows_affected() > 0 || old_groups != new_groups {
                scounts.updated += 1;
            }
            *id
        } else {
            let (id,): (i64,) = sqlx::query_as(
                "INSERT INTO servers (name, hostname, port, username, auth_method, password, ssh_key_id, use_become, enabled,
                                      description, capabilities, device_type, platform, snmp)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14) RETURNING id",
            )
            .bind(&s.name)
            .bind(&s.hostname)
            .bind(s.port)
            .bind(&s.username)
            .bind(&s.auth_method)
            .bind(&password)
            .bind(if s.auth_method == "key" { key_id } else { None })
            .bind(s.use_become)
            .bind(s.enabled)
            .bind(&s.description)
            .bind(&caps)
            .bind(&s.device_type)
            .bind(&s.platform)
            .bind(&snmp)
            .fetch_one(&mut **tx)
            .await?;
            scounts.created += 1;
            id
        };
        sqlx::query("DELETE FROM server_group_members WHERE server_id = $1").bind(id).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO server_group_members (group_id, server_id) SELECT unnest($1::bigint[]), $2")
            .bind(&new_groups)
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    let server_ids = ids_by_name(tx, "servers").await?;

    // ---- tasks ----
    let mut tcounts = Counts::default();
    let existing = ids_by_name(tx, "tasks").await?;
    let stored_params: HashMap<String, (String, Value)> =
        sqlx::query_as::<_, (String, String, Value)>("SELECT name, kind, parameters FROM tasks")
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(|(n, k, p)| (n, (k, p)))
            .collect();
    for t in &c.tasks {
        let kind: TaskKind = t.kind.parse().map_err(bad)?;
        let mut params = kind.sanitize_params(&t.parameters).map_err(bad)?;
        // same effective parameters (stored row only lacks defaults of newer
        // parameters): keep the stored value, so the task is not "changed"
        if let Some((k, old)) = stored_params.get(&t.name) {
            if k == kind.as_str() && kind.sanitize_params(old).is_ok_and(|o| o == params) {
                params = old.clone();
            }
        }
        let playbook = super::tasks::resolve_playbook(st, kind, t.playbook.as_deref())
            .await
            .map_err(|e| bad(format!("task '{}': {e}", t.name)))?;
        let servers = map_names(&t.servers, &server_ids);
        let excluded: Vec<i64> = map_names(&t.excluded_servers, &server_ids).into_iter().filter(|s| !servers.contains(s)).collect();
        let groups = map_names(&t.groups, &group_ids);
        let is_update = existing.contains_key(&t.name);
        let q = if let Some(id) = existing.get(&t.name) {
            // only tasks that really differ are written (and counted as updated)
            sqlx::query(
                "UPDATE tasks SET kind = $2, description = $3, parameters = $4, server_ids = $5, periodic = $6, interval_seconds = $7,
                        enabled = $8, group_ids = $9, all_servers = $10, excluded_server_ids = $11, playbook = $12, updated_at = now()
                 WHERE id = $1 AND (kind, description, parameters, server_ids, periodic, interval_seconds, enabled, group_ids,
                                    all_servers, excluded_server_ids, playbook)
                       IS DISTINCT FROM ($2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
            )
            .bind(id)
        } else {
            tcounts.created += 1;
            sqlx::query(
                "INSERT INTO tasks (name, kind, description, parameters, server_ids, periodic, interval_seconds, enabled, group_ids,
                                    all_servers, excluded_server_ids, playbook)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
            )
            .bind(&t.name)
        };
        let res = q
            .bind(kind.as_str())
            .bind(&t.description)
            .bind(params)
            .bind(&servers)
            .bind(t.periodic)
            .bind(t.interval_seconds)
            .bind(t.enabled)
            .bind(&groups)
            .bind(t.all_servers)
            .bind(&excluded)
            .bind(playbook)
            .execute(&mut **tx)
            .await?;
        if is_update && res.rows_affected() > 0 {
            tcounts.updated += 1;
        }
    }

    // ---- replace: delete what is not in the file ----
    if replace {
        let keep = |list: Vec<&str>| list.into_iter().map(str::to_string).collect::<Vec<String>>();
        tcounts.deleted = sqlx::query("DELETE FROM tasks WHERE NOT (name = ANY($1))")
            .bind(keep(c.tasks.iter().map(|t| t.name.as_str()).collect()))
            .execute(&mut **tx)
            .await?
            .rows_affected() as usize;
        let gone: Vec<i64> = sqlx::query_as::<_, (i64,)>("SELECT id FROM servers WHERE NOT (name = ANY($1))")
            .bind(keep(c.servers.iter().map(|s| s.name.as_str()).collect()))
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(|r| r.0)
            .collect();
        if !gone.is_empty() {
            r.warnings.push(format!("{} server(s) not in the file are deleted together with their collected data", gone.len()));
        }
        scounts.deleted = sqlx::query("DELETE FROM servers WHERE id = ANY($1)").bind(&gone).execute(&mut **tx).await?.rows_affected() as usize;
        gcounts.deleted = sqlx::query("DELETE FROM server_groups WHERE NOT (name = ANY($1))")
            .bind(keep(c.groups.iter().map(|g| g.name.as_str()).collect()))
            .execute(&mut **tx)
            .await?
            .rows_affected() as usize;
        counts.deleted = sqlx::query("DELETE FROM ssh_keys WHERE NOT (name = ANY($1))")
            .bind(keep(c.ssh_keys.iter().map(|k| k.name.as_str()).collect()))
            .execute(&mut **tx)
            .await?
            .rows_affected() as usize;
    }
    // ids of deleted servers / groups must not stay in task targets of kept tasks
    sqlx::query(
        "UPDATE tasks SET
           server_ids = ARRAY(SELECT x FROM unnest(server_ids) x WHERE x IN (SELECT id FROM servers)),
           excluded_server_ids = ARRAY(SELECT x FROM unnest(excluded_server_ids) x WHERE x IN (SELECT id FROM servers)),
           group_ids = ARRAY(SELECT x FROM unnest(group_ids) x WHERE x IN (SELECT id FROM server_groups))",
    )
    .execute(&mut **tx)
    .await?;

    // ---- mutes and network analysis preferences ----
    let mut mcounts = Counts::default();
    let active: Vec<(i64, &MuteEntry)> = c
        .mutes
        .iter()
        .filter(|m| m.muted_until.is_none_or(|u| u > Utc::now()))
        .filter_map(|m| Some((*server_ids.get(&m.server)?, m)))
        .collect();
    if replace {
        // mutes / preferences not in the file
        let sids: Vec<i64> = active.iter().map(|(s, _)| *s).collect();
        let cats: Vec<String> = active.iter().map(|(_, m)| m.category.clone()).collect();
        let subjects: Vec<String> = active.iter().map(|(_, m)| m.subject.clone()).collect();
        mcounts.deleted = sqlx::query(
            "DELETE FROM mutes WHERE (server_id, category, subject) NOT IN
               (SELECT * FROM unnest($1::bigint[], $2::text[], $3::text[]))",
        )
        .bind(&sids)
        .bind(&cats)
        .bind(&subjects)
        .execute(&mut **tx)
        .await?
        .rows_affected() as usize;
        let keep: Vec<i64> = c.net_analysis.iter().filter_map(|p| server_ids.get(&p.server).copied()).collect();
        sqlx::query("DELETE FROM net_analysis_prefs WHERE NOT (server_id = ANY($1))").bind(&keep).execute(&mut **tx).await?;
    }
    for (sid, m) in active {
        // returns a row only when inserted or really changed
        let res = sqlx::query(
            "INSERT INTO mutes (server_id, category, muted_until, reason, subject) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (server_id, category, subject) DO UPDATE SET muted_until = EXCLUDED.muted_until, reason = EXCLUDED.reason
               WHERE (mutes.muted_until, mutes.reason) IS DISTINCT FROM (EXCLUDED.muted_until, EXCLUDED.reason)
             RETURNING (xmax = 0) AS inserted",
        )
        .bind(sid)
        .bind(&m.category)
        .bind(m.muted_until)
        .bind(&m.reason)
        .bind(&m.subject)
        .fetch_optional(&mut **tx)
        .await?;
        match res.map(|r| sqlx::Row::get::<bool, _>(&r, "inserted")) {
            Some(true) => mcounts.created += 1,
            Some(false) => mcounts.updated += 1,
            None => {}
        }
    }
    for p in &c.net_analysis {
        let Some(sid) = server_ids.get(&p.server) else { continue };
        sqlx::query(
            "INSERT INTO net_analysis_prefs (server_id, filter, interface, tool, updated_at) VALUES ($1, $2, $3, $4, now())
             ON CONFLICT (server_id) DO UPDATE SET filter = EXCLUDED.filter, interface = EXCLUDED.interface,
                     tool = EXCLUDED.tool, updated_at = now()",
        )
        .bind(sid)
        .bind(&p.filter)
        .bind(&p.interface)
        .bind(&p.tool)
        .execute(&mut **tx)
        .await?;
    }

    r.changes.insert("ssh_keys", counts);
    r.changes.insert("groups", gcounts);
    r.changes.insert("servers", scounts);
    r.changes.insert("tasks", tcounts);
    r.changes.insert("mutes", mcounts);
    if !c.includes_secrets && (!c.servers.is_empty() || !c.ssh_keys.is_empty()) {
        r.warnings.push("the file contains no secrets: stored passwords, keys and the API key are kept, new ones are missing".into());
    }
    Ok(r)
}

/// POST /api/config/import  body {config, mode: merge|replace, dry_run}
pub async fn import(State(st): State<AppState>, ApiJson(body): ApiJson<ImportBody>) -> AppResult<Json<ImportReport>> {
    validate_file(&body.config)?;
    let mut tx = st.pool.begin().await?;
    let mut report = apply(&st, &mut tx, &body.config, body.mode).await?;
    report.dry_run = body.dry_run;
    if body.dry_run {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
        tracing::info!("configuration imported ({:?}): {:?}", body.mode, report.changes);
    }
    Ok(Json(report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(v: Value) -> ConfigFile {
        let mut base = json!({"format": FORMAT, "format_version": 1});
        base.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn validates_format_references_and_values() {
        assert!(validate_file(&file(json!({}))).is_ok());
        let mut f = file(json!({}));
        f.format = "other".into();
        assert!(validate_file(&f).is_err());
        f = file(json!({}));
        f.format_version = 99;
        assert!(validate_file(&f).unwrap_err().to_string().contains("update Symoi"));
        let srv = |extra: Value| {
            let mut s = json!({"name": "a", "hostname": "h", "username": "u", "auth_method": "password"});
            s.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            s
        };
        assert!(validate_file(&file(json!({"servers": [srv(json!({}))]}))).is_ok());
        assert!(validate_file(&file(json!({"servers": [srv(json!({})), srv(json!({}))]}))).is_err(), "duplicate name");
        assert!(validate_file(&file(json!({"servers": [srv(json!({"auth_method": "key", "ssh_key": "k"}))]}))).is_err(), "missing key");
        assert!(validate_file(&file(json!({"servers": [srv(json!({"groups": ["g"]}))]}))).is_err(), "missing group");
        assert!(validate_file(&file(json!({"servers": [srv(json!({"hostname": "-oProxyCommand=x"}))]}))).is_err());
        let task = |extra: Value| {
            let mut t = json!({"name": "t", "kind": "cpu"});
            t.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            t
        };
        assert!(validate_file(&file(json!({"tasks": [task(json!({}))]}))).is_ok());
        assert!(validate_file(&file(json!({"tasks": [task(json!({"kind": "nope"}))]}))).is_err());
        assert!(validate_file(&file(json!({"tasks": [task(json!({"parameters": {"ansible_x": 1}}))]}))).is_err());
        assert!(validate_file(&file(json!({"tasks": [task(json!({"servers": ["ghost"]}))]}))).is_err());
        assert!(validate_file(&file(json!({"tasks": [task(json!({"interval_seconds": 5}))]}))).is_err());
        assert!(validate_file(&file(json!({"settings": {"disk_warn": 95, "disk_crit": 90}}))).is_err());
        assert!(validate_file(&file(json!({"mutes": [{"server": "ghost", "category": "cpu"}]}))).is_err());
    }

    #[test]
    fn secrets_are_optional_in_the_format() {
        let k: KeyEntry = serde_json::from_value(json!({"name": "k", "public_key": "ssh-ed25519 AAA"})).unwrap();
        assert!(k.private_key.is_none());
        assert!(serde_json::to_value(&k).unwrap().get("private_key").is_none(), "not written when absent");
    }
}
