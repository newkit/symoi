use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------------------
// SSH keys
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct SshKey {
    pub id: i64,
    pub name: String,
    pub key_type: String,
    pub public_key: String,
    pub fingerprint: String,
    pub used_by: i64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct SshKeyImport {
    pub name: String,
    pub private_key: String,
    pub public_key: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SshKeyGenerate {
    pub name: String,
    pub key_type: String,
    pub comment: Option<String>,
}

// ---------------------------------------------------------------------------
// Servers
// ---------------------------------------------------------------------------

/// Full server row including secrets – never serialized to API clients.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ServerRow {
    pub id: i64,
    pub name: String,
    pub hostname: String,
    pub port: i32,
    pub username: String,
    pub auth_method: String,
    pub password: Option<String>,
    pub ssh_key_id: Option<i64>,
    pub use_become: bool,
    pub enabled: bool,
    pub description: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// server groups this server belongs to
    pub group_ids: Vec<i64>,
    /// capabilities from the latest os_info result (None = not detected yet);
    /// for switches `switch`, plus `snmp` when SNMP is configured and `ssh` when a user is set (SERVER_SELECT)
    pub capabilities: Option<Vec<String>>,
    /// `server` or `switch`
    pub device_type: String,
    /// switch driver hint ('' = detect)
    pub platform: String,
    /// SNMP access (None = off), with secrets
    pub snmp: Option<sqlx::types::Json<crate::snmp::SnmpConfig>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Server {
    pub id: i64,
    pub name: String,
    pub hostname: String,
    pub port: i32,
    pub username: String,
    pub auth_method: String,
    pub has_password: bool,
    pub ssh_key_id: Option<i64>,
    pub use_become: bool,
    pub enabled: bool,
    pub description: String,
    pub group_ids: Vec<i64>,
    /// detected capabilities (linux, bsd, proxmox, pfsense, opnsense, apache,
    /// nginx, docker, podman, libvirt, …); null = not detected yet
    pub capabilities: Option<Vec<String>>,
    /// `server` or `switch`
    pub device_type: String,
    pub platform: String,
    /// SNMP access without secrets (null = off)
    pub snmp: Option<crate::snmp::SnmpView>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<ServerRow> for Server {
    fn from(r: ServerRow) -> Self {
        Server {
            id: r.id,
            name: r.name,
            hostname: r.hostname,
            port: r.port,
            username: r.username,
            auth_method: r.auth_method,
            has_password: r.password.as_deref().is_some_and(|p| !p.is_empty()),
            ssh_key_id: r.ssh_key_id,
            use_become: r.use_become,
            enabled: r.enabled,
            description: r.description,
            group_ids: r.group_ids,
            capabilities: r.capabilities,
            device_type: r.device_type,
            platform: r.platform,
            snmp: r.snmp.map(|c| c.0.view()),
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServerInput {
    pub name: String,
    pub hostname: String,
    pub port: Option<i32>,
    /// SSH login; may be empty for switches (SNMP only)
    #[serde(default)]
    pub username: String,
    #[serde(default = "default_auth_method")]
    pub auth_method: String,
    pub password: Option<String>,
    pub ssh_key_id: Option<i64>,
    pub use_become: Option<bool>,
    pub enabled: Option<bool>,
    pub description: Option<String>,
    /// group membership; omitted = unchanged (on update)
    pub group_ids: Option<Vec<i64>>,
    /// capabilities (manually selected or probed); omitted = unchanged.
    /// The OS information task replaces them with the detected ones.
    pub capabilities: Option<Vec<String>>,
    /// `server` (default) or `switch`; omitted = unchanged (on update)
    pub device_type: Option<String>,
    /// switch driver: '' (detect), fs_fsos, lenovo_cnos, lenovo_enos, generic
    pub platform: Option<String>,
    /// SNMP access; omitted = unchanged (on update), `{"enabled": false}` = off
    pub snmp: Option<crate::snmp::SnmpInput>,
}

fn default_auth_method() -> String {
    "password".into()
}

pub const DEVICE_TYPES: [&str; 2] = ["server", "switch"];
pub const PLATFORMS: [&str; 5] = ["", "fs_fsos", "lenovo_cnos", "lenovo_enos", "generic"];
/// Capabilities Symoi derives itself; never stored from input.
/// `ssh` marks a switch with SSH access (a user name is set).
pub const DERIVED_CAPABILITIES: [&str; 3] = ["switch", "snmp", "ssh"];

impl ServerInput {
    /// Device type after applying the input to `existing` (None = new device).
    pub fn device_type_or(&self, existing: Option<&str>) -> String {
        self.device_type.clone().or_else(|| existing.map(str::to_string)).unwrap_or_else(|| "server".into())
    }

    pub fn validate(&self) -> Result<(), String> {
        let host_ok = |s: &str| {
            !s.is_empty()
                && !s.starts_with('-')
                && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_' | '[' | ']'))
        };
        if self.name.trim().is_empty() {
            return Err("name is required".into());
        }
        if !host_ok(self.hostname.trim()) {
            return Err("hostname must be a valid host name or IP address".into());
        }
        if let Some(t) = &self.device_type {
            if !DEVICE_TYPES.contains(&t.as_str()) {
                return Err("device_type must be 'server' or 'switch'".into());
            }
        }
        if let Some(p) = &self.platform {
            if !PLATFORMS.contains(&p.as_str()) {
                return Err(format!("platform must be one of: {}", PLATFORMS[1..].join(", ")));
            }
        }
        let switch = self.device_type.as_deref() == Some("switch");
        let user = self.username.trim();
        if (!switch || !user.is_empty()) && (user.is_empty() || user.starts_with('-') || user.chars().any(|c| c.is_whitespace() || c == '@')) {
            return Err("username is invalid".into());
        }
        if let Some(p) = self.port {
            if !(1..=65535).contains(&p) {
                return Err("port must be between 1 and 65535".into());
            }
        }
        for c in self.capabilities.iter().flatten() {
            if c.is_empty() || c.len() > 32 || !c.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_') {
                return Err(format!("invalid capability '{c}'"));
            }
        }
        if self.capabilities.as_ref().is_some_and(|c| c.len() > 64) {
            return Err("too many capabilities".into());
        }
        match self.auth_method.as_str() {
            "password" => {}
            "key" if self.ssh_key_id.is_some() => {}
            "key" => return Err("an SSH key must be selected for key authentication".into()),
            _ => return Err("auth_method must be 'password' or 'key'".into()),
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Tasks & runs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TaskRow {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub description: String,
    pub parameters: Value,
    pub server_ids: Vec<i64>,
    pub group_ids: Vec<i64>,
    pub periodic: bool,
    pub interval_seconds: Option<i32>,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// runs on every server (except the excluded ones)
    pub all_servers: bool,
    pub excluded_server_ids: Vec<i64>,
    /// own playbook text; None = the built-in playbook of the kind
    pub playbook: Option<String>,
}

/// Task targets: all servers / listed servers / members of listed groups,
/// minus excluded servers. Shared by the task API and the per-server view.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Targets {
    pub all_servers: bool,
    pub server_ids: Vec<i64>,
    pub group_ids: Vec<i64>,
    pub excluded_server_ids: Vec<i64>,
}

impl Targets {
    /// Included by "all servers" or one of the groups (not by its own entry).
    pub fn includes_implicitly(&self, server_groups: &[i64]) -> bool {
        self.all_servers || self.group_ids.iter().any(|g| server_groups.contains(g))
    }

    pub fn applies_to(&self, server_id: i64, server_groups: &[i64]) -> bool {
        !self.excluded_server_ids.contains(&server_id)
            && (self.server_ids.contains(&server_id) || self.includes_implicitly(server_groups))
    }

    /// Make the task run (or not run) on one server, changing as little as
    /// possible: an explicit entry is added/removed; a server that is
    /// included via "all servers" or a group is excluded / no longer excluded.
    pub fn set_server(&mut self, server_id: i64, server_groups: &[i64], run: bool) {
        self.excluded_server_ids.retain(|&s| s != server_id);
        self.server_ids.retain(|&s| s != server_id);
        let implicit = self.includes_implicitly(server_groups);
        if run && !implicit {
            self.server_ids.push(server_id);
            self.server_ids.sort_unstable();
        } else if !run && implicit {
            self.excluded_server_ids.push(server_id);
            self.excluded_server_ids.sort_unstable();
        }
    }
}

impl TaskRow {
    pub fn targets(&self) -> Targets {
        Targets {
            all_servers: self.all_servers,
            server_ids: self.server_ids.clone(),
            group_ids: self.group_ids.clone(),
            excluded_server_ids: self.excluded_server_ids.clone(),
        }
    }

    /// See [`Targets::applies_to`].
    pub fn applies_to(&self, server: &ServerRow) -> bool {
        self.targets().applies_to(server.id, &server.group_ids)
    }

    /// The server has what the task kind needs (see `TaskKind::requires`).
    pub fn supported_by(&self, server: &ServerRow) -> bool {
        self.kind.parse::<crate::kinds::TaskKind>().is_ok_and(|k| k.supported_by(server.capabilities.as_deref()))
    }

    /// Targets the server and the server supports it – where it actually runs.
    pub fn runs_on(&self, server: &ServerRow) -> bool {
        self.applies_to(server) && self.supported_by(server)
    }

    pub fn unsupported_message(&self, server: &ServerRow) -> String {
        match &server.capabilities {
            None => format!("'{}' needs detected server capabilities – run the OS information task on {} first", self.name, server.name),
            Some(c) => format!("{} does not support '{}' (detected: {}) – run the OS information task to detect again", server.name, self.name, if c.is_empty() { "nothing".to_string() } else { c.join(", ") }),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LastRun {
    pub started_at: DateTime<Utc>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Task {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub description: String,
    pub parameters: Value,
    pub all_servers: bool,
    pub server_ids: Vec<i64>,
    pub group_ids: Vec<i64>,
    pub excluded_server_ids: Vec<i64>,
    /// own playbook text; null = the built-in playbook of the kind
    pub playbook: Option<String>,
    pub periodic: bool,
    pub interval_seconds: Option<i32>,
    pub effective_interval_seconds: i32,
    pub enabled: bool,
    pub last_run: Option<LastRun>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaskInput {
    pub name: String,
    pub kind: String,
    pub description: Option<String>,
    pub parameters: Option<Value>,
    /// omitted: true when neither servers nor groups are given (compatible
    /// with clients from before 0.0.20, where "no targets" meant all servers)
    pub all_servers: Option<bool>,
    pub server_ids: Option<Vec<i64>>,
    pub group_ids: Option<Vec<i64>>,
    pub excluded_server_ids: Option<Vec<i64>>,
    /// own playbook; omitted / null / identical to the built-in one = built-in
    pub playbook: Option<String>,
    pub periodic: Option<bool>,
    pub interval_seconds: Option<i32>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct TaskRun {
    pub id: i64,
    pub task_id: i64,
    pub task_name: String,
    pub server_id: i64,
    pub server_name: String,
    pub kind: String,
    pub status: String,
    pub error: Option<String>,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub duration_ms: Option<i64>,
    /// user who started the run; null = scheduler / automatic follow-up
    pub triggered_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct TaskRunDetail {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub run: TaskRun,
    pub output: String,
}

// ---------------------------------------------------------------------------
// Results & logs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ResultPoint {
    pub id: i64,
    pub collected_at: DateTime<Utc>,
    pub data: Value,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct LogFile {
    pub id: i64,
    pub server_id: i64,
    pub path: String,
    pub collected_at: DateTime<Utc>,
    pub size_bytes: i64,
    pub truncated: bool,
    pub error_count: i32,
    pub warning_count: i32,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct LogFileDetail {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub file: LogFile,
    pub findings: Value,
    pub content: String,
}

// ---------------------------------------------------------------------------
// Mutes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Mute {
    pub id: i64,
    pub server_id: i64,
    /// Issue category (`cpu`, `disk`, `contact`, …) or `*` for all alarms.
    pub category: String,
    /// One entry of the category (the issue's `subject`, e.g. a mount point);
    /// "" = the whole category.
    pub subject: String,
    /// `None` = muted indefinitely.
    pub muted_until: Option<DateTime<Utc>>,
    pub reason: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MuteInput {
    pub server_id: i64,
    pub category: String,
    /// Mute only this entry of the category (an issue's `subject`); None / "" = the whole category.
    #[serde(default)]
    pub subject: Option<String>,
    /// `None` or 0 = indefinitely.
    pub duration_seconds: Option<i64>,
    pub reason: Option<String>,
}

// ---------------------------------------------------------------------------
// Network analysis (live capture)
// ---------------------------------------------------------------------------

/// Stored per-server settings of the Network Analysis page.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct NetAnalysisPrefs {
    pub server_id: i64,
    pub filter: String,
    pub interface: String,
    /// auto | tshark | tcpdump
    pub tool: String,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct NetPrefsInput {
    /// capture filter (BPF); omitted = keep the stored value
    pub filter: Option<String>,
    /// omitted = keep the stored value
    pub interface: Option<String>,
    /// omitted = keep the stored value
    pub tool: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct NetStartItem {
    pub server_id: i64,
    /// overrides the stored settings for this start (and is persisted)
    pub filter: Option<String>,
    pub interface: Option<String>,
    pub tool: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct NetStartBody {
    pub servers: Vec<NetStartItem>,
}

#[derive(Debug, Deserialize)]
pub struct NetStopBody {
    /// empty = stop all captures
    pub server_ids: Vec<i64>,
}

// ---------------------------------------------------------------------------
// Server groups
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Group {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub server_ids: Vec<i64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GroupInput {
    pub name: String,
    pub description: Option<String>,
    /// members; omitted = unchanged (on update)
    pub server_ids: Option<Vec<i64>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn server(id: i64, groups: &[i64]) -> ServerRow {
        ServerRow {
            id, name: format!("s{id}"), hostname: "h".into(), port: 22, username: "u".into(),
            auth_method: "password".into(), password: None, ssh_key_id: None, use_become: false,
            enabled: true, description: String::new(), created_at: Utc::now(), updated_at: Utc::now(),
            group_ids: groups.to_vec(), capabilities: None, device_type: "server".into(), platform: String::new(), snmp: None,
        }
    }

    fn task(servers: &[i64], groups: &[i64]) -> TaskRow {
        TaskRow {
            id: 1, name: "t".into(), kind: "cpu".into(), description: String::new(), parameters: serde_json::json!({}),
            server_ids: servers.to_vec(), group_ids: groups.to_vec(), periodic: true, interval_seconds: None,
            enabled: true, created_at: Utc::now(), updated_at: Utc::now(),
            all_servers: servers.is_empty() && groups.is_empty(), excluded_server_ids: vec![], playbook: None,
        }
    }

    #[test]
    fn task_targeting() {
        assert!(task(&[], &[]).applies_to(&server(1, &[])), "no targets = all servers");
        assert!(task(&[1], &[]).applies_to(&server(1, &[])));
        assert!(!task(&[2], &[]).applies_to(&server(1, &[])));
        assert!(task(&[], &[10]).applies_to(&server(1, &[10, 11])), "member of a target group");
        assert!(!task(&[], &[10]).applies_to(&server(1, &[11])));
        assert!(task(&[2], &[10]).applies_to(&server(1, &[10])), "servers or groups");
        let mut none = task(&[], &[]);
        none.all_servers = false;
        assert!(!none.applies_to(&server(1, &[])), "no targets and not all servers = nowhere");
        let mut excl = task(&[], &[10]);
        excl.excluded_server_ids = vec![1];
        assert!(!excl.applies_to(&server(1, &[10])) && excl.applies_to(&server(2, &[10])), "excluded from the group");
    }

    #[test]
    fn set_server_changes_as_little_as_possible() {
        let t = |all, s: &[i64], g: &[i64], x: &[i64]| Targets {
            all_servers: all, server_ids: s.to_vec(), group_ids: g.to_vec(), excluded_server_ids: x.to_vec(),
        };
        // explicit entries are added and removed
        let mut a = t(false, &[2], &[], &[]);
        a.set_server(1, &[], true);
        assert_eq!(a, t(false, &[1, 2], &[], &[]));
        a.set_server(1, &[], false);
        assert_eq!(a, t(false, &[2], &[], &[]));
        a.set_server(2, &[], false);
        assert_eq!(a, t(false, &[], &[], &[]), "last server removed: runs nowhere, not everywhere");
        // all servers / groups: exclude and re-include
        let mut b = t(true, &[], &[], &[]);
        b.set_server(1, &[], false);
        assert_eq!(b, t(true, &[], &[], &[1]));
        assert!(!b.applies_to(1, &[]) && b.applies_to(2, &[]));
        b.set_server(1, &[], true);
        assert_eq!(b, t(true, &[], &[], &[]));
        let mut c = t(false, &[], &[10], &[]);
        c.set_server(1, &[10], false);
        assert_eq!(c, t(false, &[], &[10], &[1]));
        c.set_server(3, &[11], true);
        assert_eq!(c, t(false, &[3], &[10], &[1]), "not in the group: explicit entry");
        // the result always matches the request
        for run in [true, false] {
            for start in [t(true, &[1], &[10], &[]), t(false, &[], &[], &[1]), t(false, &[1], &[10], &[1])] {
                let mut x = start.clone();
                x.set_server(1, &[10], run);
                assert_eq!(x.applies_to(1, &[10]), run, "{start:?} -> {run}");
            }
        }
    }

    #[test]
    fn capability_filter() {
        let mut t = task(&[], &[]);
        let mut s = server(1, &[]);
        t.kind = "webserver".into();
        assert!(t.applies_to(&s) && !t.runs_on(&s), "not detected yet");
        s.capabilities = Some(vec!["linux".into(), "nginx".into()]);
        assert!(t.runs_on(&s));
        s.capabilities = Some(vec!["linux".into()]);
        assert!(!t.runs_on(&s));
        assert!(t.unsupported_message(&s).contains("detected: linux"));
        t.kind = "disk_io".into();
        assert!(t.runs_on(&s));
        s.capabilities = Some(vec!["freebsd".into(), "bsd".into(), "pfsense".into()]);
        assert!(!t.runs_on(&s), "Linux only");
        t.kind = "cpu".into();
        assert!(t.runs_on(&s));
    }
}
