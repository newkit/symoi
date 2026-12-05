//! Runs a single ansible playbook against a single server.
//!
//! For each run a private temp directory is created containing
//! * `inventory.json` (0600) – connection data incl. password / key path,
//! * `id_key` (0600)       – the private key if key authentication is used,
//! * `vars.json`           – task parameters + `output_file` / `output_dir`.
//!
//! Every playbook writes its result as JSON to `output_file` on the
//! controller; the logs playbook additionally fetches files into `output_dir`.

use anyhow::Context;
use serde_json::{json, Map, Value};
use std::{
    collections::HashSet,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{LazyLock, Mutex},
    time::Duration,
};
use tempfile::TempDir;
use tokio::process::Command;

pub const HOST_ALIAS: &str = "target";

/// Which playbook a run uses.
#[derive(Debug, Clone, Copy)]
pub enum Playbook<'a> {
    /// built-in file in the playbook directory
    File(&'a str),
    /// a task's own playbook text
    Inline(&'a str),
}

#[derive(Debug, Clone)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Option<String>,
    pub private_key: Option<String>,
    pub use_become: bool,
    /// Password for sudo (become); usually the login password.
    pub become_password: Option<String>,
    /// Override the ansible connection plugin (`local` is used by tests).
    pub connection: Option<String>,
    /// SNMP access for SNMP kinds (None = not configured)
    pub snmp: Option<crate::snmp::SnmpTarget>,
}

impl Target {
    pub fn local() -> Self {
        Target {
            host: "localhost".into(),
            port: 22,
            user: std::env::var("USER").unwrap_or_else(|_| "root".into()),
            password: None,
            private_key: None,
            use_become: false,
            become_password: None,
            connection: Some("local".into()),
            snmp: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Runner {
    pub bin: String,
    pub playbook_dir: PathBuf,
    pub timeout: Duration,
    pub host_key_checking: bool,
    /// tasks may run their own playbook text (config backend.custom_playbooks)
    pub custom_playbooks: bool,
}

#[derive(Debug)]
pub struct Outcome {
    pub success: bool,
    pub unreachable: bool,
    pub exit_code: Option<i32>,
    pub output: String,
    pub result: Option<Value>,
    pub error: Option<String>,
    /// Kept alive so callers can read fetched files from `output_dir()`.
    pub workdir: TempDir,
}

impl Outcome {
    pub fn output_dir(&self) -> PathBuf {
        self.workdir.path().join("out")
    }
}

impl Runner {
    pub fn from_config(c: &crate::config::Config) -> Self {
        Runner {
            bin: c.ansible_playbook_bin.clone(),
            playbook_dir: c.playbook_dir.clone(),
            timeout: c.run_timeout,
            host_key_checking: c.host_key_checking,
            custom_playbooks: c.custom_playbooks,
        }
    }

    pub fn build_inventory(&self, target: &Target, key_path: Option<&Path>) -> Value {
        let mut host = Map::new();
        host.insert("ansible_host".into(), json!(target.host));
        host.insert("ansible_port".into(), json!(target.port));
        host.insert("ansible_user".into(), json!(target.user));
        if let Some(conn) = &target.connection {
            host.insert("ansible_connection".into(), json!(conn));
        }
        if let Some(pw) = target.password.as_deref().filter(|p| !p.is_empty()) {
            host.insert("ansible_password".into(), json!(pw));
        }
        if let Some(pw) = target.become_password.as_deref().filter(|p| !p.is_empty() && target.use_become) {
            host.insert("ansible_become_password".into(), json!(pw));
        }
        if let Some(k) = key_path {
            host.insert("ansible_ssh_private_key_file".into(), json!(k.to_string_lossy()));
        }
        let mut ssh_args = String::from("-o ConnectTimeout=15 -o ServerAliveInterval=15");
        if !self.host_key_checking {
            ssh_args.push_str(" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null");
        }
        host.insert("ansible_ssh_common_args".into(), json!(ssh_args));
        json!({ "all": { "hosts": { HOST_ALIAS: host } } })
    }

    /// Run `playbook` (file name inside `playbook_dir`) against `target`.
    /// `params` must already be sanitized (see `TaskKind::sanitize_params`).
    pub async fn run(&self, playbook: &str, target: &Target, params: &Value) -> anyhow::Result<Outcome> {
        self.run_inner(Playbook::File(playbook), target, params, self.timeout, false).await
    }

    /// Like `run`, but never reuses an SSH connection another run left open
    /// (ControlPersist): for checks that must verify the given credentials
    /// (connection test, capability probe).
    pub async fn run_fresh(&self, playbook: &str, target: &Target, params: &Value) -> anyhow::Result<Outcome> {
        self.run_inner(Playbook::File(playbook), target, params, self.timeout, true).await
    }

    /// Like `run`, with an explicit timeout (e.g. longer for server updates).
    pub async fn run_with_timeout(
        &self,
        playbook: &str,
        target: &Target,
        params: &Value,
        timeout: Duration,
    ) -> anyhow::Result<Outcome> {
        self.run_inner(Playbook::File(playbook), target, params, timeout, false).await
    }

    /// Run a built-in playbook file or a task's own playbook text.
    pub async fn run_playbook(&self, playbook: Playbook<'_>, target: &Target, params: &Value, timeout: Duration) -> anyhow::Result<Outcome> {
        self.run_inner(playbook, target, params, timeout, false).await
    }

    /// Write a task's own playbook into `dir`, next to links to the built-in
    /// helper directories (includes/, group_vars/) so that copies of
    /// built-in playbooks keep working.
    async fn write_inline(&self, dir: &Path, content: &str) -> anyhow::Result<PathBuf> {
        let path = dir.join("task-playbook.yml");
        write_private(&path, content.as_bytes()).await?;
        for sub in ["files", "includes", "group_vars"] {
            let src = self.playbook_dir.join(sub);
            if src.is_dir() {
                tokio::fs::symlink(src.canonicalize()?, dir.join(sub)).await?;
            }
        }
        Ok(path)
    }

    /// `ansible-playbook --syntax-check` of a playbook text (nothing runs on
    /// any server). Err = the error message.
    pub async fn syntax_check(&self, content: &str) -> Result<(), String> {
        let check = async {
            let workdir = tempfile::Builder::new().prefix("symo-check-").tempdir()?;
            let path = self.write_inline(workdir.path(), content).await?;
            let out = Command::new(&self.bin)
                .arg("--syntax-check")
                .arg("-i")
                .arg("localhost,")
                .arg(&path)
                .current_dir(workdir.path())
                .env("ANSIBLE_NOCOLOR", "1")
                .env("ANSIBLE_DEPRECATION_WARNINGS", "0")
                .env("ANSIBLE_RETRY_FILES_ENABLED", "0")
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output();
            let out = tokio::time::timeout(Duration::from_secs(60), out).await.context("syntax check timed out")??;
            anyhow::Ok(out)
        };
        let out = check.await.map_err(|e| format!("{e:#}"))?;
        if out.status.success() {
            return Ok(());
        }
        let text = format!("{}{}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout));
        let msg: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty() && !l.contains("[WARNING]")).collect();
        Err(msg.join("\n").replace("task-playbook.yml", "playbook").chars().take(2000).collect())
    }

    async fn run_inner(
        &self,
        playbook: Playbook<'_>,
        target: &Target,
        params: &Value,
        timeout: Duration,
        fresh_connection: bool,
    ) -> anyhow::Result<Outcome> {
        let workdir = tempfile::Builder::new().prefix("symo-run-").tempdir()?;
        let dir = workdir.path();
        let playbook_path = match playbook {
            Playbook::File(name) => {
                let p = self.playbook_dir.join(name);
                anyhow::ensure!(p.is_file(), "playbook not found: {}", p.display());
                p.canonicalize()?
            }
            Playbook::Inline(content) => {
                anyhow::ensure!(self.custom_playbooks, "the task has its own playbook, but editing playbooks is disabled on this installation (backend.custom_playbooks)");
                self.write_inline(dir, content).await?
            }
        };
        let out_dir = dir.join("out");
        tokio::fs::create_dir(&out_dir).await?;

        let key_path = match target.private_key.as_deref().filter(|k| !k.trim().is_empty()) {
            Some(k) => {
                let p = dir.join("id_key");
                let mut k = k.replace("\r\n", "\n");
                if !k.ends_with('\n') {
                    k.push('\n');
                }
                write_private(&p, k.as_bytes()).await?;
                Some(p)
            }
            None => None,
        };

        let inv_path = dir.join("inventory.json");
        write_private(&inv_path, serde_json::to_vec_pretty(&self.build_inventory(target, key_path.as_deref()))?.as_slice())
            .await?;

        let output_file = dir.join("result.json");
        let mut vars = params.as_object().cloned().unwrap_or_default();
        vars.insert("output_file".into(), json!(output_file.to_string_lossy()));
        vars.insert("output_dir".into(), json!(out_dir.to_string_lossy()));
        vars.insert("use_become".into(), json!(target.use_become));
        // the device has an SSH login (switches may be SNMP only)
        vars.insert("symo_ssh".into(), json!(!target.user.trim().is_empty()));
        if let Some(snmp) = &target.snmp {
            // secrets go into a private snmp.conf (SNMPCONFPATH), never on a command line
            vars.insert("symo_snmp_version".into(), json!(snmp.version.as_str()));
            vars.insert("symo_snmp_peer".into(), json!(snmp.peer));
            match &snmp.conf {
                Some(conf) => {
                    let conf_dir = dir.join("snmp");
                    tokio::fs::create_dir(&conf_dir).await?;
                    tokio::fs::set_permissions(&conf_dir, std::fs::Permissions::from_mode(0o700)).await?;
                    write_private(&conf_dir.join("snmp.conf"), conf.as_bytes()).await?;
                    vars.insert("symo_snmp_confdir".into(), json!(conf_dir.to_string_lossy()));
                }
                None => {
                    vars.insert("symo_snmp_problem".into(), json!(snmp.problem.clone().unwrap_or_default()));
                }
            }
        }
        let vars_path = dir.join("vars.json");
        write_private(&vars_path, serde_json::to_vec(&Value::Object(vars))?.as_slice()).await?;

        let mut cmd = Command::new(&self.bin);
        cmd.arg(&playbook_path)
            .arg("-i")
            .arg(&inv_path)
            .arg("-e")
            .arg(format!("@{}", vars_path.display()))
            .current_dir(dir)
            .env("ANSIBLE_HOST_KEY_CHECKING", if self.host_key_checking { "True" } else { "False" })
            .env("ANSIBLE_NOCOLOR", "1")
            .env("ANSIBLE_FORCE_COLOR", "0")
            .env("ANSIBLE_RETRY_FILES_ENABLED", "0")
            .env("ANSIBLE_PYTHON_INTERPRETER", "auto_silent")
            .env("ANSIBLE_DEPRECATION_WARNINGS", "0")
            .env("ANSIBLE_TIMEOUT", "20")
            .env("ANSIBLE_STDOUT_CALLBACK", "default")
            // one SSH session per task instead of several: faster, and fewer
            // login shells (with their profile scripts) on the monitored host
            .env("ANSIBLE_PIPELINING", "1")
            // ControlPersist sockets are shared between runs per host/port/user
            // (~/.ansible/cp); a private directory forces a new login
            .env("ANSIBLE_SSH_CONTROL_PATH_DIR", if fresh_connection { dir.join("cp") } else { default_control_dir() })
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // own process group, so ansible-playbook *and* its ssh/sshpass
            // children can be killed together (timeout, shutdown)
            .process_group(0)
            .kill_on_drop(true);

        let child = cmd.spawn().with_context(|| format!("failed to start {}", self.bin))?;
        // Kills the whole group if this future is dropped or times out before
        // ansible-playbook finished.
        let mut group = ProcessGroup::register(child.id());
        let (exit_code, output) = match tokio::time::timeout(timeout, child.wait_with_output()).await {
            Ok(res) => {
                group.disarm();
                let out = res?;
                let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
                let err = String::from_utf8_lossy(&out.stderr);
                if !err.trim().is_empty() {
                    text.push_str("\n--- stderr ---\n");
                    text.push_str(&err);
                }
                (out.status.code(), text)
            }
            Err(_) => {
                return Ok(Outcome {
                    success: false,
                    unreachable: false,
                    exit_code: None,
                    output: String::new(),
                    result: None,
                    error: Some(format!("timed out after {}s", timeout.as_secs())),
                    workdir,
                })
            }
        };

        let result = match tokio::fs::read(&output_file).await {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes).ok(),
            Err(_) => None,
        };
        let unreachable = exit_code == Some(4) || output.contains("UNREACHABLE!");
        let success = exit_code == Some(0) && result.is_some();
        let error = if success {
            None
        } else {
            Some(extract_error(&output).unwrap_or_else(|| match exit_code {
                Some(0) => "playbook did not produce a result".into(),
                Some(c) => format!("ansible-playbook exited with code {c}"),
                None => "ansible-playbook was terminated".into(),
            }))
        };
        Ok(Outcome { success, unreachable, exit_code, output, result, error, workdir })
    }
}

// ---------------------------------------------------------------------------
// Process group bookkeeping
// ---------------------------------------------------------------------------

/// Process groups of currently running ansible-playbook invocations.
static RUNNING_GROUPS: LazyLock<Mutex<HashSet<i32>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

fn signal_group(pgid: i32, sig: i32) {
    if pgid > 1 {
        // SAFETY: plain syscall; a negative pid addresses the process group
        unsafe {
            libc::kill(-pgid, sig);
        }
    }
}

/// Terminate a process group: SIGTERM now, SIGKILL after a grace period.
fn terminate_group(pgid: i32) {
    signal_group(pgid, libc::SIGTERM);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        signal_group(pgid, libc::SIGKILL);
    });
}

/// Registered while ansible-playbook runs. Dropping it before `disarm()`
/// (timeout, cancelled future) kills the whole process group.
struct ProcessGroup {
    pgid: Option<i32>,
    armed: bool,
}

impl ProcessGroup {
    fn register(pid: Option<u32>) -> Self {
        let pgid = pid.and_then(|p| i32::try_from(p).ok());
        if let Some(g) = pgid {
            RUNNING_GROUPS.lock().unwrap().insert(g);
        }
        ProcessGroup { pgid, armed: true }
    }

    /// ansible-playbook exited normally; leave remaining processes (e.g. the
    /// ssh ControlPersist master, which exits by itself) alone.
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if let Some(g) = self.pgid {
            RUNNING_GROUPS.lock().unwrap().remove(&g);
            if self.armed {
                terminate_group(g);
            }
        }
    }
}

/// Kill all running ansible-playbook process groups (backend shutdown).
/// Returns the number of groups signalled.
pub async fn kill_all_running() -> usize {
    let groups: Vec<i32> = RUNNING_GROUPS.lock().unwrap().drain().collect();
    for g in &groups {
        signal_group(*g, libc::SIGTERM);
    }
    if !groups.is_empty() {
        tokio::time::sleep(Duration::from_secs(2)).await;
        for g in &groups {
            signal_group(*g, libc::SIGKILL);
        }
    }
    groups.len()
}

async fn write_private(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    tokio::fs::write(path, bytes).await?;
    tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).await?;
    Ok(())
}

/// Extract a human readable error message from ansible-playbook output.
pub fn extract_error(output: &str) -> Option<String> {
    for line in output.lines() {
        let l = line.trim();
        let is_fatal = l.starts_with("fatal:") || (l.contains("UNREACHABLE!") && l.contains("=>"));
        if is_fatal {
            let prefix = if l.contains("UNREACHABLE!") { "unreachable: " } else { "" };
            if let Some(idx) = l.find("=> ") {
                let payload = &l[idx + 3..];
                if let Ok(v) = serde_json::from_str::<Value>(payload) {
                    let msg = ["msg", "stderr", "module_stderr", "stdout"]
                        .iter()
                        .filter_map(|k| v.get(k).and_then(Value::as_str))
                        .find(|s| !s.trim().is_empty())
                        .map(|s| s.trim().to_string());
                    if let Some(m) = msg {
                        return Some(format!("{prefix}{}", truncate(&m, 2000)));
                    }
                }
                return Some(format!("{prefix}{}", truncate(payload, 2000)));
            }
            return Some(truncate(l, 2000));
        }
        if let Some(rest) = l.strip_prefix("ERROR!") {
            return Some(truncate(rest.trim(), 2000));
        }
    }
    None
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runner(hkc: bool) -> Runner {
        Runner { bin: "ansible-playbook".into(), playbook_dir: ".".into(), timeout: Duration::from_secs(5), host_key_checking: hkc, custom_playbooks: true }
    }

    #[test]
    fn inventory_with_password_and_become() {
        let t = Target {
            host: "web1.example.com".into(),
            port: 2222,
            user: "admin".into(),
            password: Some("s3cret".into()),
            private_key: None,
            use_become: true,
            become_password: Some("s3cret".into()),
            connection: None,
            snmp: None,
        };
        let inv = runner(false).build_inventory(&t, None);
        let h = &inv["all"]["hosts"][HOST_ALIAS];
        assert_eq!(h["ansible_host"], "web1.example.com");
        assert_eq!(h["ansible_port"], 2222);
        assert_eq!(h["ansible_user"], "admin");
        assert_eq!(h["ansible_password"], "s3cret");
        assert_eq!(h["ansible_become_password"], "s3cret");
        assert!(h.get("ansible_ssh_private_key_file").is_none());
        assert!(h["ansible_ssh_common_args"].as_str().unwrap().contains("StrictHostKeyChecking=no"));
    }

    #[test]
    fn inventory_with_key() {
        let t = Target { password: None, use_become: false, ..Target::local() };
        let inv = runner(true).build_inventory(&t, Some(Path::new("/tmp/x/id_key")));
        let h = &inv["all"]["hosts"][HOST_ALIAS];
        assert_eq!(h["ansible_ssh_private_key_file"], "/tmp/x/id_key");
        assert_eq!(h["ansible_connection"], "local");
        assert!(h.get("ansible_password").is_none());
        assert!(!h["ansible_ssh_common_args"].as_str().unwrap().contains("StrictHostKeyChecking"));
    }

    #[test]
    fn extracts_fatal_message() {
        let out = r#"
TASK [Read /proc/loadavg] ****
fatal: [target]: FAILED! => {"changed": false, "msg": "No such file", "rc": 2}
PLAY RECAP ****"#;
        assert_eq!(extract_error(out).unwrap(), "No such file");
    }

    #[test]
    fn extracts_unreachable_message() {
        let out = r#"fatal: [target]: UNREACHABLE! => {"changed": false, "msg": "Failed to connect to the host via ssh: Connection refused", "unreachable": true}"#;
        assert_eq!(extract_error(out).unwrap(), "unreachable: Failed to connect to the host via ssh: Connection refused");
    }

    #[test]
    fn extracts_syntax_error() {
        assert_eq!(extract_error("ERROR! the playbook could not be found").unwrap(), "the playbook could not be found");
        assert!(extract_error("PLAY RECAP\nok=1").is_none());
    }
}

/// Ansible's default ControlPath directory (shared between runs).
fn default_control_dir() -> PathBuf {
    std::env::var_os("ANSIBLE_SSH_CONTROL_PATH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into())).join(".ansible/cp"))
}
