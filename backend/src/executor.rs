//! Executes a task on a server: run the playbook, store results and logs.

use crate::{
    analysis,
    ansible::{Outcome, Playbook, Runner, Target},
    db,
    kinds::{LogsData, LogsDataFile, LogsPlaybookFile, LogsPlaybookOutput, OsInfoData, ProxmoxData, TaskKind},
    llm, logs,
    models::{ServerRow, TaskRow},
};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::sync::Semaphore;

const MAX_OUTPUT: usize = 64 * 1024;

#[derive(Clone)]
pub struct Executor {
    inner: Arc<Inner>,
}

struct Inner {
    pool: PgPool,
    runner: Runner,
    sem: Semaphore,
    inflight: Mutex<HashSet<(i64, i64)>>,
}

/// Removes the (task, server) pair from the in-flight set when dropped.
struct InflightGuard {
    inner: Arc<Inner>,
    key: (i64, i64),
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.inner.inflight.lock().unwrap().remove(&self.key);
    }
}

impl Executor {
    pub fn new(pool: PgPool, runner: Runner, max_concurrent: usize) -> Self {
        Executor {
            inner: Arc::new(Inner {
                pool,
                runner,
                sem: Semaphore::new(max_concurrent.max(1)),
                inflight: Mutex::new(HashSet::new()),
            }),
        }
    }

    pub fn runner(&self) -> &Runner {
        &self.inner.runner
    }

    pub fn is_running(&self, task_id: i64, server_id: i64) -> bool {
        self.inner.inflight.lock().unwrap().contains(&(task_id, server_id))
    }

    /// Queue a run in the background. Returns false if this task is already
    /// running (or queued) for this server.
    pub fn spawn(&self, task: TaskRow, server: ServerRow) -> bool {
        self.spawn_by(task, server, None)
    }

    /// Like `spawn`, recording the user who started the run.
    pub fn spawn_by(&self, task: TaskRow, server: ServerRow, by: Option<String>) -> bool {
        let key = (task.id, server.id);
        if !self.inner.inflight.lock().unwrap().insert(key) {
            return false;
        }
        let guard = InflightGuard { inner: self.inner.clone(), key };
        let this = self.clone();
        tokio::spawn(async move {
            let _guard = guard;
            let Ok(_permit) = this.inner.sem.acquire().await else { return };
            if let Err(e) = this.execute_by(&task, &server, by.as_deref()).await {
                tracing::error!(task = task.id, server = server.id, "run failed to record: {e:#}");
            }
        });
        true
    }

    /// Run synchronously (used by tests and `spawn`). Returns the run id.
    pub async fn execute(&self, task: &TaskRow, server: &ServerRow) -> anyhow::Result<i64> {
        self.execute_by(task, server, None).await
    }

    /// `by`: user who started the run (None = scheduler / follow-up).
    pub async fn execute_by(&self, task: &TaskRow, server: &ServerRow, by: Option<&str>) -> anyhow::Result<i64> {
        let pool = &self.inner.pool;
        let (run_id,): (i64,) = sqlx::query_as(
            "INSERT INTO task_runs (task_id, server_id, kind, status, triggered_by) VALUES ($1, $2, $3, 'running', $4) RETURNING id",
        )
        .bind(task.id)
        .bind(server.id)
        .bind(&task.kind)
        .bind(by)
        .fetch_one(pool)
        .await?;
        let started = Instant::now();
        tracing::info!(run = run_id, task = %task.name, server = %server.name, "starting run");

        let result = self.run_inner(task, server, run_id).await;
        let duration_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        let (status, unreachable, error, output) = match result {
            Ok((output, Ok(()))) => ("success", false, None, output),
            Ok((output, Err((unreachable, e)))) => ("failed", unreachable, Some(e), output),
            Err(e) => ("failed", false, Some(format!("{e:#}")), String::new()),
        };
        if let Some(e) = &error {
            tracing::warn!(run = run_id, task = %task.name, server = %server.name, "run failed: {e}");
        }
        sqlx::query(
            "UPDATE task_runs SET status = $2, unreachable = $3, error = $4, output = $5,
                    finished_at = now(), duration_ms = $6 WHERE id = $1",
        )
        .bind(run_id)
        .bind(status)
        .bind(unreachable)
        .bind(error)
        .bind(truncate_output(&output))
        .bind(duration_ms)
        .execute(pool)
        .await?;
        Ok(run_id)
    }

    /// Returns (ansible output, Ok | Err((unreachable, message))).
    async fn run_inner(
        &self,
        task: &TaskRow,
        server: &ServerRow,
        run_id: i64,
    ) -> anyhow::Result<(String, Result<(), (bool, String)>)> {
        let pool = &self.inner.pool;
        let kind: TaskKind = task.kind.parse().map_err(anyhow::Error::msg)?;
        let params = kind.sanitize_params(&task.parameters).map_err(anyhow::Error::msg)?;
        if kind.is_internal() {
            return self.run_internal(kind, task, server, run_id, &params).await;
        }
        let target = db::target_for(pool, server).await?;
        let runner = &self.inner.runner;
        let timeout = kind.timeout().map_or(runner.timeout, |t| t.max(runner.timeout));
        let file = kind.playbook();
        let playbook = match task.playbook.as_deref() {
            Some(text) => Playbook::Inline(text),
            None if kind == TaskKind::Custom => anyhow::bail!("custom task without a playbook"),
            None => Playbook::File(&file),
        };
        let params = match kind {
            TaskKind::BackupCoverage => match self.coverage_vars(server, params).await? {
                Ok(p) => p,
                Err(e) => return Ok((String::new(), Err((false, e)))),
            },
            _ => params,
        };
        let outcome = runner.run_playbook(playbook, &target, &params, timeout).await?;
        if !outcome.success {
            let err = outcome.error.clone().unwrap_or_else(|| "unknown error".into());
            // e.g. the check report of a stopped release upgrade: kept with the failed run
            if let Some(data) = outcome.result.clone().filter(|_| kind.keeps_result_on_failure()) {
                match kind.normalize_output(data) {
                    Ok(d) => self.store_result(server.id, task.id, run_id, kind, &d).await?,
                    Err(e) => tracing::warn!(run = run_id, "result of the failed run not stored: {e}"),
                }
            }
            return Ok((outcome.output, Err((outcome.unreachable, err))));
        }
        let raw = outcome.result.clone().unwrap_or(Value::Null);
        let data = match kind.normalize_output(raw) {
            Ok(d) => d,
            Err(e) => return Ok((outcome.output, Err((false, e)))),
        };
        let data = match kind {
            TaskKind::Logs => self.store_logs(server.id, run_id, data, &outcome).await?,
            TaskKind::Webserver => self.store_web_logs(server.id, run_id, data, &outcome).await?,
            _ => data,
        };

        self.store_result(server.id, task.id, run_id, kind, &data).await?;
        match kind {
            TaskKind::Upgrade => self.refresh(server, &[TaskKind::Updates, TaskKind::Packages, TaskKind::OsInfo]).await,
            // new release: version, packages and updates changed
            TaskKind::ReleaseUpgrade if data.get("upgraded") == Some(&Value::Bool(true)) => {
                self.refresh(server, &[TaskKind::OsInfo, TaskKind::Updates, TaskKind::Packages]).await
            }
            TaskKind::Autoremove => self.refresh(server, &[TaskKind::Updates, TaskKind::Packages]).await,
            TaskKind::Cleanup => self.refresh(server, &[TaskKind::Disk]).await,
            // new boot id clears the "reboot required" warning
            TaskKind::Reboot => self.refresh(server, &[TaskKind::OsInfo]).await,
            _ => {}
        }
        Ok((outcome.output, Ok(())))
    }

    async fn store_result(&self, server_id: i64, task_id: i64, run_id: i64, kind: TaskKind, data: &Value) -> sqlx::Result<()> {
        let collected_at: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
            "INSERT INTO results (server_id, task_id, run_id, kind, data) VALUES ($1, $2, $3, $4, $5) RETURNING collected_at",
        )
        .bind(server_id)
        .bind(task_id)
        .bind(run_id)
        .bind(kind.as_str())
        .bind(data)
        .fetch_one(&self.inner.pool)
        .await?;
        // MAC history: sightings with the run's timestamp
        if kind == TaskKind::MacTable {
            crate::macs::record(&self.inner.pool, server_id, collected_at, data).await?;
        }
        // detected capabilities replace the configured ones
        if kind == TaskKind::OsInfo {
            if let Some(mut caps) = data.get("capabilities").and_then(|c| serde_json::from_value::<Vec<String>>(c.clone()).ok()) {
                caps.sort();
                caps.dedup();
                sqlx::query("UPDATE servers SET capabilities = $2 WHERE id = $1")
                    .bind(server_id)
                    .bind(caps)
                    .execute(&self.inner.pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Tasks that run inside the backend (no ansible): log analysis, backup coverage.
    async fn run_internal(
        &self,
        kind: TaskKind,
        task: &TaskRow,
        server: &ServerRow,
        run_id: i64,
        params: &Value,
    ) -> anyhow::Result<(String, Result<(), (bool, String)>)> {
        let pool = &self.inner.pool;
        match kind {
            TaskKind::LogAnalysis => {
                let settings = llm::load(pool).await?;
                let os: Option<OsInfoData> = sqlx::query_as::<_, (Value,)>(
                    "SELECT data FROM results WHERE server_id = $1 AND kind = 'os_info' ORDER BY collected_at DESC LIMIT 1",
                )
                .bind(server.id)
                .fetch_optional(pool)
                .await?
                .and_then(|(v,)| serde_json::from_value(v).ok());
                let label = format!("{} ({})", server.name, server.hostname);
                let p = analysis::AnalysisParams::from_value(params);
                match analysis::run(pool, &settings, server.id, &label, os.as_ref(), &p).await {
                    Ok((data, log)) => {
                        let data = serde_json::to_value(data)?;
                        self.store_result(server.id, task.id, run_id, kind, &data).await?;
                        Ok((log, Ok(())))
                    }
                    Err(e) => Ok((String::new(), Err((false, e)))),
                }
            }
            _ => anyhow::bail!("{kind} has no internal implementation"),
        }
    }

    /// Backup coverage compares stored data only: the latest Proxmox VE result
    /// of this server and the latest result of every monitored Backup Server
    /// are passed to the playbook as variables.
    async fn coverage_vars(&self, server: &ServerRow, params: Value) -> anyhow::Result<Result<Value, String>> {
        let pool = &self.inner.pool;
        let pve: Option<Value> = sqlx::query_as::<_, (Value,)>(
            "SELECT data FROM results WHERE server_id = $1 AND kind = 'proxmox' ORDER BY collected_at DESC LIMIT 1",
        )
        .bind(server.id)
        .fetch_optional(pool)
        .await?
        .map(|(v,)| v);
        let Some(pve) = pve.filter(|p| {
            serde_json::from_value::<ProxmoxData>(p.clone()).is_ok_and(|d| d.available && d.error.is_none())
        }) else {
            return Ok(Err("no Proxmox VE data of this server yet – run the Proxmox VE task first".into()));
        };
        // newest result of every monitored, enabled Backup Server
        let rows = sqlx::query_as::<_, (i64, String, String, Value)>(
            "SELECT DISTINCT ON (r.server_id) r.server_id, s.name, s.hostname, r.data FROM results r \
             JOIN servers s ON s.id = r.server_id WHERE r.kind = 'pbs' AND s.enabled \
             ORDER BY r.server_id, r.collected_at DESC",
        )
        .fetch_all(pool)
        .await?;
        let sources: Vec<Value> = rows
            .into_iter()
            .map(|(server_id, name, hostname, data)| json!({"server_id": server_id, "name": name, "hostname": hostname, "data": data}))
            .collect();
        Ok(Ok(coverage_params(params, &pve, &Value::Array(sources))))
    }

    /// Queue the given kinds' tasks for this server right away (data is
    /// outdated after an update or reboot).
    async fn refresh(&self, server: &ServerRow, follow_up: &[TaskKind]) {
        match db::task_rows(&self.inner.pool).await {
            Ok(tasks) => {
                for t in tasks.into_iter().filter(|t| {
                    t.enabled
                        && t.runs_on(server)
                        && t.kind.parse::<TaskKind>().is_ok_and(|k| follow_up.contains(&k))
                }) {
                    self.spawn(t, server.clone());
                }
            }
            Err(e) => tracing::warn!("could not queue follow-up tasks: {e}"),
        }
    }

    /// Read the fetched log files, analyze and store them.
    async fn store_logs(&self, server_id: i64, run_id: i64, data: Value, outcome: &Outcome) -> anyhow::Result<Value> {
        let out: LogsPlaybookOutput = serde_json::from_value(data)?;
        let files = self.store_log_files(server_id, run_id, out.files, outcome).await?;
        Ok(serde_json::to_value(LogsData { files })?)
    }

    /// Web server logs: store the transferred files like the "Log files"
    /// task (Logs tab, analysis) and keep only the references in the result.
    async fn store_web_logs(&self, server_id: i64, run_id: i64, mut data: Value, outcome: &Outcome) -> anyhow::Result<Value> {
        let raw = data.get_mut("log_files").map(Value::take).unwrap_or(Value::Array(vec![]));
        let files: Vec<LogsPlaybookFile> = serde_json::from_value(raw)?;
        let stored = self.store_log_files(server_id, run_id, files, outcome).await?;
        data["log_files"] = serde_json::to_value(stored)?;
        Ok(data)
    }

    async fn store_log_files(&self, server_id: i64, run_id: i64, input: Vec<LogsPlaybookFile>, outcome: &Outcome) -> anyhow::Result<Vec<LogsDataFile>> {
        let out_dir = outcome.output_dir();
        let mut files = Vec::new();
        for f in input {
            let mut entry = LogsDataFile {
                path: f.path.clone(),
                exists: f.exists,
                size: f.size,
                truncated: f.truncated,
                log_file_id: None,
                error: f.error.clone(),
                error_count: 0,
                warning_count: 0,
            };
            // only plain file names produced by the playbook are accepted
            let local = f.local_file.filter(|n| !n.is_empty() && !n.contains('/') && !n.starts_with('.'));
            if let Some(name) = local {
                match tokio::fs::read(out_dir.join(&name)).await {
                    Ok(bytes) => {
                        let content = String::from_utf8_lossy(&bytes).replace('\0', "");
                        let analysis = logs::analyze(&content);
                        let size = if f.size > 0 { f.size } else { bytes.len() as u64 };
                        entry.size = size;
                        entry.error_count = i32::try_from(analysis.error_count).unwrap_or(i32::MAX);
                        entry.warning_count = i32::try_from(analysis.warning_count).unwrap_or(i32::MAX);
                        let (id,): (i64,) = sqlx::query_as(
                            "INSERT INTO log_files (server_id, run_id, path, size_bytes, truncated,
                                                    error_count, warning_count, findings, content)
                             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
                        )
                        .bind(server_id)
                        .bind(run_id)
                        .bind(&f.path)
                        .bind(i64::try_from(size).unwrap_or(i64::MAX))
                        .bind(f.truncated)
                        .bind(entry.error_count)
                        .bind(entry.warning_count)
                        .bind(json!(analysis.findings))
                        .bind(content)
                        .fetch_one(&self.inner.pool)
                        .await?;
                        entry.log_file_id = Some(id);
                    }
                    Err(e) => entry.error = Some(format!("transferred file missing: {e}")),
                }
            }
            files.push(entry);
        }
        Ok(files)
    }

    /// Check connectivity with the ping playbook.
    /// Run the OS information playbook once without storing anything: OS
    /// name and capabilities of a (possibly not yet saved) server.
    pub async fn probe(&self, target: &Target) -> Result<OsInfoData, String> {
        let o = self.inner.runner.run_fresh("os_info.yml", target, &json!({})).await.map_err(|e| format!("{e:#}"))?;
        if !o.success {
            return Err(o.error.unwrap_or_else(|| "probe failed".into()));
        }
        let v = o.result.ok_or("the probe returned no result")?;
        serde_json::from_value(v).map_err(|e| format!("unexpected probe result: {e}"))
    }

    /// Syntax check of a playbook text (see `Runner::syntax_check`).
    pub async fn syntax_check(&self, content: &str) -> Result<(), String> {
        self.inner.runner.syntax_check(content).await
    }

    pub async fn test_connection(&self, target: &Target) -> (bool, String) {
        match self.inner.runner.run_fresh("ping.yml", target, &json!({})).await {
            Ok(o) if o.success => (true, "Connection successful".into()),
            Ok(o) => (false, o.error.unwrap_or_else(|| "connection failed".into())),
            Err(e) => (false, format!("{e:#}")),
        }
    }

    /// SSH login check without Python (switches): raw command, exit code ignored.
    pub async fn test_ssh_login(&self, target: &Target) -> (bool, String) {
        match self.inner.runner.run_fresh("ssh_login.yml", target, &json!({})).await {
            Ok(o) if o.success => (true, "SSH login successful".into()),
            Ok(o) => (false, o.error.unwrap_or_else(|| "SSH login failed".into())),
            Err(e) => (false, format!("{e:#}")),
        }
    }

    /// One SNMP query (system group) with the device's SNMP settings.
    pub async fn test_snmp(&self, target: &Target) -> (bool, String) {
        let params = json!({"snmp_timeout": 3, "snmp_retries": 1});
        let o = match self.inner.runner.run_fresh(&TaskKind::Snmp.playbook(), target, &params).await {
            Ok(o) => o,
            Err(e) => return (false, format!("{e:#}")),
        };
        let data = o.result.ok_or_else(|| o.error.unwrap_or_else(|| "SNMP test failed".into())).and_then(|r| TaskKind::Snmp.normalize_output(r));
        match data.map(serde_json::from_value::<crate::kinds::SnmpData>) {
            Ok(Ok(d)) => snmp_test_message(&d),
            Ok(Err(e)) => (false, e.to_string()),
            Err(e) => (false, e),
        }
    }
}

/// Result line of an SNMP connection test.
pub fn snmp_test_message(d: &crate::kinds::SnmpData) -> (bool, String) {
    if !d.available {
        return (false, format!("SNMP: {}", d.error.as_deref().unwrap_or("no response")));
    }
    let what = [d.vendor.as_deref(), d.model.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let name = if d.system.name.is_empty() { "device" } else { d.system.name.as_str() };
    (true, format!("SNMP v{} OK: {name}{} – {} interfaces", d.version.as_deref().unwrap_or("?"), if what.is_empty() { String::new() } else { format!(" ({what})") }, d.interfaces.len()))
}

fn truncate_output(s: &str) -> String {
    if s.len() <= MAX_OUTPUT {
        return s.to_string();
    }
    let half = MAX_OUTPUT / 2;
    let mut head = half;
    while !s.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = s.len() - half;
    while !s.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{}\n\n… [{} bytes truncated] …\n\n{}", &s[..head], tail - head, &s[tail..])
}

/// Task parameters plus the stored data for the backup coverage playbook.
/// The data is base64 encoded JSON: Ansible templates strings in extra vars,
/// and guest names or notes templates ("{{guestname}}") come from the servers.
pub fn coverage_params(params: Value, pve: &Value, sources: &Value) -> Value {
    use base64::Engine;
    let b64 = |v: &Value| base64::engine::general_purpose::STANDARD.encode(v.to_string());
    let mut p = match params {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    p.insert("symo_pve_b64".into(), Value::String(b64(pve)));
    p.insert("symo_pbs_servers_b64".into(), Value::String(b64(sources)));
    Value::Object(p)
}

#[cfg(test)]
mod tests {
    use super::{coverage_params, truncate_output};
    use base64::Engine;
    use serde_json::json;

    #[test]
    fn coverage_params_encode_the_data() {
        let pve = json!({"guests": [{"vmid": 100, "name": "{{ lookup('pipe','id') }}"}]});
        let src = json!([{"server_id": 1, "name": "pbs", "hostname": "pbs1", "data": {}}]);
        let p = coverage_params(json!({"max_age_hours": 12}), &pve, &src);
        assert_eq!(p["max_age_hours"], 12);
        let dec = |k: &str| -> serde_json::Value {
            let raw = base64::engine::general_purpose::STANDARD.decode(p[k].as_str().unwrap()).unwrap();
            serde_json::from_slice(&raw).unwrap()
        };
        assert_eq!(dec("symo_pve_b64"), pve);
        assert_eq!(dec("symo_pbs_servers_b64"), src);
        // no template markers reach the extra vars
        assert!(!p.to_string().contains("{{"));
    }

    #[test]
    fn output_truncation_keeps_head_and_tail() {
        let s = format!("HEAD{}TAIL", "x".repeat(200_000));
        let t = truncate_output(&s);
        assert!(t.len() < 70_000);
        assert!(t.starts_with("HEAD"));
        assert!(t.ends_with("TAIL"));
        assert_eq!(truncate_output("short"), "short");
    }
}
