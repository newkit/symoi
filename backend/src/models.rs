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
    /// capabilities from the latest os_info result (None = not detected yet)
    pub capabilities: Option<Vec<String>>,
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
    pub username: String,
    pub auth_method: String,
    pub password: Option<String>,
    pub ssh_key_id: Option<i64>,
    pub use_become: Option<bool>,
    pub enabled: Option<bool>,
    pub description: Option<String>,
    /// group membership; omitted = unchanged (on update)
    pub group_ids: Option<Vec<i64>>,
}

impl ServerInput {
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
        let user = self.username.trim();
        if user.is_empty() || user.starts_with('-') || user.chars().any(|c| c.is_whitespace() || c == '@') {
            return Err("username is invalid".into());
        }
        if let Some(p) = self.port {
            if !(1..=65535).contains(&p) {
                return Err("port must be between 1 and 65535".into());
            }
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
}

impl TaskRow {
    /// No targets = all servers; otherwise listed servers and members of
    /// listed groups.
    pub fn applies_to(&self, server: &ServerRow) -> bool {
        (self.server_ids.is_empty() && self.group_ids.is_empty())
            || self.server_ids.contains(&server.id)
            || self.group_ids.iter().any(|g| server.group_ids.contains(g))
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
    pub server_ids: Vec<i64>,
    pub group_ids: Vec<i64>,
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
    pub server_ids: Option<Vec<i64>>,
    pub group_ids: Option<Vec<i64>>,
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
    /// `None` = muted indefinitely.
    pub muted_until: Option<DateTime<Utc>>,
    pub reason: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MuteInput {
    pub server_id: i64,
    pub category: String,
    /// `None` or 0 = indefinitely.
    pub duration_seconds: Option<i64>,
    pub reason: Option<String>,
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
            group_ids: groups.to_vec(), capabilities: None,
        }
    }

    fn task(servers: &[i64], groups: &[i64]) -> TaskRow {
        TaskRow {
            id: 1, name: "t".into(), kind: "cpu".into(), description: String::new(), parameters: serde_json::json!({}),
            server_ids: servers.to_vec(), group_ids: groups.to_vec(), periodic: true, interval_seconds: None,
            enabled: true, created_at: Utc::now(), updated_at: Utc::now(),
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
