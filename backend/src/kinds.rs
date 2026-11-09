//! Task kinds: metadata, parameter specs and typed playbook output.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{fmt, str::FromStr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Cpu,
    Memory,
    IoPressure,
    Disk,
    Network,
    OsInfo,
    Packages,
    Updates,
    Logs,
    Upgrade,
}

impl TaskKind {
    pub const ALL: [TaskKind; 10] = [
        TaskKind::Cpu,
        TaskKind::Memory,
        TaskKind::IoPressure,
        TaskKind::Disk,
        TaskKind::Network,
        TaskKind::OsInfo,
        TaskKind::Packages,
        TaskKind::Updates,
        TaskKind::Logs,
        TaskKind::Upgrade,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            TaskKind::Cpu => "cpu",
            TaskKind::Memory => "memory",
            TaskKind::IoPressure => "io_pressure",
            TaskKind::Disk => "disk",
            TaskKind::Network => "network",
            TaskKind::OsInfo => "os_info",
            TaskKind::Packages => "packages",
            TaskKind::Updates => "updates",
            TaskKind::Logs => "logs",
            TaskKind::Upgrade => "upgrade",
        }
    }

    pub fn playbook(&self) -> String {
        format!("{}.yml", self.as_str())
    }

    /// Tasks that change the server (instead of only collecting data). They
    /// are never part of "run all" and the seeded task is not periodic.
    pub fn is_action(&self) -> bool {
        matches!(self, TaskKind::Upgrade)
    }

    pub fn category(&self) -> &'static str {
        if self.is_action() {
            "action"
        } else if self.is_health() {
            "health"
        } else {
            "status"
        }
    }

    /// Run timeout for this kind; `None` = the configured RUN_TIMEOUT_SECS.
    pub fn timeout(&self) -> Option<std::time::Duration> {
        match self {
            TaskKind::Upgrade => Some(std::time::Duration::from_secs(3600)),
            _ => None,
        }
    }

    pub fn is_health(&self) -> bool {
        matches!(
            self,
            TaskKind::Cpu | TaskKind::Memory | TaskKind::IoPressure | TaskKind::Disk | TaskKind::Network
        )
    }

    pub fn label(&self) -> &'static str {
        match self {
            TaskKind::Cpu => "CPU load",
            TaskKind::Memory => "Memory usage",
            TaskKind::IoPressure => "IO pressure",
            TaskKind::Disk => "Disk usage",
            TaskKind::Network => "Network connectivity",
            TaskKind::OsInfo => "OS information",
            TaskKind::Packages => "Installed packages",
            TaskKind::Updates => "Outstanding updates",
            TaskKind::Logs => "Log files",
            TaskKind::Upgrade => "Update server",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            TaskKind::Cpu => "Load average (1/5/15 min) and number of CPUs from /proc/loadavg.",
            TaskKind::Memory => "RAM and swap usage from /proc/meminfo.",
            TaskKind::IoPressure => "IO pressure stall information (PSI) from /proc/pressure/io.",
            TaskKind::Disk => "Usage of all local, non-pseudo filesystems (df).",
            TaskKind::Network => "Ping a target host from the server, optionally check a TCP port.",
            TaskKind::OsInfo => "OS vendor, version, kernel (patch level), architecture and uptime.",
            TaskKind::Packages => "List of installed packages (ansible package_facts).",
            TaskKind::Updates => "Upgradable packages and packages that can be auto-removed (apt/dnf/yum/zypper).",
            TaskKind::Logs => "Transfer log files and the systemd journal, store and analyze them for errors and warnings.",
            TaskKind::Upgrade => "Install all outstanding package updates (apt/dnf/yum/zypper). Changes the server! Needs sudo/become or root. Optionally removes unneeded packages and reboots if required.",
        }
    }

    /// Default interval for seeded tasks (`None` = global default).
    /// Whether the seeded default task runs periodically.
    pub fn seed_periodic(&self) -> bool {
        !self.is_action()
    }

    pub fn seed_interval(&self) -> Option<i32> {
        match self {
            TaskKind::OsInfo | TaskKind::Packages | TaskKind::Updates | TaskKind::Logs => Some(3600),
            _ => None,
        }
    }

    pub fn params(&self) -> Vec<ParamSpec> {
        match self {
            TaskKind::Network => vec![
                ParamSpec::new("target_host", "Target host", ParamType::String, json!("1.1.1.1"),
                    "Host name or IP address the server must be able to reach."),
                ParamSpec::new("ping_count", "Ping count", ParamType::Number, json!(3), "Number of ICMP echo requests."),
                ParamSpec::new("check_port", "TCP port", ParamType::Number, json!(0),
                    "Optional TCP port to check on the target (0 = no port check)."),
            ],
            TaskKind::Updates => vec![ParamSpec::new(
                "refresh_cache", "Refresh package cache", ParamType::Boolean, json!(false),
                "Refresh package metadata before checking (apt needs sudo/become).",
            )],
            TaskKind::Logs => vec![
                ParamSpec::new("paths", "Log files", ParamType::StringList,
                    json!(["/var/log/syslog", "/var/log/messages", "/var/log/auth.log", "/var/log/secure"]),
                    "Absolute paths of log files to transfer (missing files are skipped)."),
                ParamSpec::new("max_bytes", "Max bytes per file", ParamType::Number, json!(524288),
                    "Only the last N bytes of each file are transferred."),
                ParamSpec::new("journal", "Include systemd journal", ParamType::Boolean, json!(true),
                    "Also collect journal entries with priority warning or higher."),
                ParamSpec::new("journal_lines", "Journal lines", ParamType::Number, json!(2000),
                    "Number of most recent journal entries to collect."),
            ],
            TaskKind::Upgrade => vec![
                ParamSpec::new("refresh_cache", "Refresh package cache", ParamType::Boolean, json!(true),
                    "Refresh package metadata before upgrading."),
                ParamSpec::new("autoremove", "Remove unneeded packages", ParamType::Boolean, json!(false),
                    "Also remove packages that are no longer needed (autoremove)."),
                ParamSpec::new("reboot_if_required", "Reboot if required", ParamType::Boolean, json!(false),
                    "Reboot the server when the update requires it (e.g. new kernel)."),
            ],
            _ => vec![],
        }
    }

    /// Validate user supplied parameters against the spec, fill defaults and
    /// drop nothing silently: unknown keys are rejected so that no arbitrary
    /// ansible variables can be injected through extra-vars.
    pub fn sanitize_params(&self, input: &Value) -> Result<Value, String> {
        let empty = Map::new();
        let obj = match input {
            Value::Null => &empty,
            Value::Object(m) => m,
            _ => return Err("parameters must be an object".into()),
        };
        let specs = self.params();
        if let Some(unknown) = obj.keys().find(|k| !specs.iter().any(|s| &s.key == *k)) {
            return Err(format!("unknown parameter '{unknown}' for task kind {}", self.as_str()));
        }
        let mut out = Map::new();
        for spec in specs {
            let v = obj.get(&spec.key).filter(|v| !v.is_null()).cloned().unwrap_or(spec.default.clone());
            let v = spec.ty.coerce(&spec.key, v)?;
            validate_value(&spec.key, &v)?;
            out.insert(spec.key.clone(), v);
        }
        Ok(Value::Object(out))
    }

    /// Validate and normalize the JSON written by a playbook.
    pub fn normalize_output(&self, v: Value) -> Result<Value, String> {
        fn norm<T: serde::de::DeserializeOwned + Serialize>(v: Value) -> Result<Value, String> {
            let t: T = serde_json::from_value(v).map_err(|e| format!("unexpected playbook output: {e}"))?;
            serde_json::to_value(t).map_err(|e| e.to_string())
        }
        match self {
            TaskKind::Cpu => norm::<CpuData>(v),
            TaskKind::Memory => norm::<MemoryData>(v),
            TaskKind::IoPressure => norm::<IoPressureData>(v),
            TaskKind::Disk => norm::<DiskData>(v),
            TaskKind::Network => norm::<NetworkData>(v),
            TaskKind::OsInfo => norm::<OsInfoData>(v),
            TaskKind::Packages => norm::<PackagesData>(v),
            TaskKind::Updates => norm::<UpdatesData>(v),
            TaskKind::Logs => norm::<LogsPlaybookOutput>(v),
            TaskKind::Upgrade => norm::<UpgradeData>(v),
        }
    }
}

fn validate_value(key: &str, v: &Value) -> Result<(), String> {
    match key {
        "target_host" => {
            let s = v.as_str().unwrap_or_default();
            let ok = !s.is_empty()
                && !s.starts_with('-')
                && s.len() <= 253
                && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_'));
            if !ok {
                return Err("target_host must be a valid host name or IP address".into());
            }
        }
        "check_port" => {
            if !(0..=65535).contains(&v.as_i64().unwrap_or(-1)) {
                return Err("check_port must be between 0 and 65535".into());
            }
        }
        "ping_count" => {
            if !(1..=100).contains(&v.as_i64().unwrap_or(0)) {
                return Err("ping_count must be between 1 and 100".into());
            }
        }
        "max_bytes" => {
            if !(1024..=50 * 1024 * 1024).contains(&v.as_i64().unwrap_or(0)) {
                return Err("max_bytes must be between 1024 and 52428800".into());
            }
        }
        "journal_lines" => {
            if !(1..=100_000).contains(&v.as_i64().unwrap_or(0)) {
                return Err("journal_lines must be between 1 and 100000".into());
            }
        }
        "paths" => {
            for p in v.as_array().into_iter().flatten() {
                let s = p.as_str().unwrap_or_default();
                if !s.starts_with('/') || s.contains('\0') || s.contains('\n') {
                    return Err(format!("log path '{s}' must be an absolute path"));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

impl fmt::Display for TaskKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TaskKind {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        TaskKind::ALL
            .iter()
            .copied()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| format!("unknown task kind '{s}'"))
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ParamType {
    String,
    Number,
    Boolean,
    StringList,
}

impl ParamType {
    fn coerce(&self, key: &str, v: Value) -> Result<Value, String> {
        match (self, v) {
            (ParamType::String, Value::String(s)) => Ok(Value::String(s.trim().to_string())),
            (ParamType::Number, Value::Number(n)) => Ok(Value::Number(n)),
            (ParamType::Number, Value::String(s)) => s
                .trim()
                .parse::<i64>()
                .map(|n| json!(n))
                .map_err(|_| format!("parameter '{key}' must be a number")),
            (ParamType::Boolean, Value::Bool(b)) => Ok(Value::Bool(b)),
            (ParamType::StringList, Value::Array(a)) => {
                let mut out = Vec::new();
                for item in a {
                    match item {
                        Value::String(s) if !s.trim().is_empty() => out.push(json!(s.trim())),
                        Value::String(_) => {}
                        _ => return Err(format!("parameter '{key}' must be a list of strings")),
                    }
                }
                Ok(Value::Array(out))
            }
            (ParamType::StringList, Value::String(s)) => Ok(json!(s
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>())),
            (t, _) => Err(format!("parameter '{key}' has the wrong type (expected {t:?})")),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ParamSpec {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub ty: ParamType,
    pub default: Value,
    pub help: String,
}

impl ParamSpec {
    fn new(key: &str, label: &str, ty: ParamType, default: Value, help: &str) -> Self {
        Self { key: key.into(), label: label.into(), ty, default, help: help.into() }
    }
}

#[derive(Debug, Serialize)]
pub struct TaskKindInfo {
    pub kind: TaskKind,
    pub label: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub playbook: String,
    pub params: Vec<ParamSpec>,
}

pub fn kind_infos() -> Vec<TaskKindInfo> {
    TaskKind::ALL
        .iter()
        .map(|k| TaskKindInfo {
            kind: *k,
            label: k.label(),
            category: k.category(),
            description: k.description(),
            playbook: k.playbook(),
            params: k.params(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Typed playbook outputs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CpuData {
    pub load1: f64,
    pub load5: f64,
    pub load15: f64,
    pub cpu_count: u32,
    pub running_procs: u32,
    pub total_procs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MemoryData {
    pub mem_total_kb: u64,
    pub mem_available_kb: u64,
    pub mem_used_percent: f64,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
    pub swap_used_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PressureLine {
    pub avg10: f64,
    pub avg60: f64,
    pub avg300: f64,
    pub total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IoPressureData {
    pub available: bool,
    pub some: Option<PressureLine>,
    pub full: Option<PressureLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Filesystem {
    pub device: String,
    pub fstype: String,
    pub size_kb: u64,
    pub used_kb: u64,
    pub available_kb: u64,
    pub used_percent: f64,
    pub mount: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiskData {
    pub filesystems: Vec<Filesystem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NetworkData {
    pub target: String,
    pub transmitted: u32,
    pub received: u32,
    pub packet_loss_percent: f64,
    pub rtt_avg_ms: Option<f64>,
    pub reachable: bool,
    pub port: Option<u16>,
    pub port_open: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OsInfoData {
    pub distribution: String,
    pub version: String,
    pub major_version: String,
    pub release: String,
    pub os_family: String,
    pub kernel: String,
    pub architecture: String,
    pub hostname: String,
    pub uptime_seconds: u64,
    pub pkg_mgr: String,
    /// Changes with every boot (empty for data collected before 0.0.9).
    #[serde(default)]
    pub boot_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Package {
    pub name: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub version: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub arch: String,
}

fn null_as_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PackagesData {
    pub count: usize,
    pub packages: Vec<Package>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdateEntry {
    pub name: String,
    pub version: String,
    pub repo: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdatesData {
    pub pkg_mgr: String,
    pub upgradable: Vec<UpdateEntry>,
    pub removable: Vec<String>,
}

/// Output of upgrade.yml.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpgradeData {
    pub pkg_mgr: String,
    pub upgraded: Vec<UpdateEntry>,
    pub removed: Vec<String>,
    /// Updates still outstanding afterwards.
    pub remaining: usize,
    /// A reboot is required and was not performed.
    pub reboot_required: bool,
    pub rebooted: bool,
    pub boot_id: String,
}

/// Raw output of logs.yml (before the backend stores the files).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LogsPlaybookOutput {
    pub files: Vec<LogsPlaybookFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LogsPlaybookFile {
    pub path: String,
    pub exists: bool,
    pub size: u64,
    pub truncated: bool,
    pub local_file: Option<String>,
    pub error: Option<String>,
}

/// Stored result for the logs kind (what the API returns as `LogsData`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LogsData {
    pub files: Vec<LogsDataFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LogsDataFile {
    pub path: String,
    pub exists: bool,
    pub size: u64,
    pub truncated: bool,
    pub log_file_id: Option<i64>,
    pub error: Option<String>,
    #[serde(default)]
    pub error_count: i32,
    #[serde(default)]
    pub warning_count: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_roundtrip() {
        for k in TaskKind::ALL {
            assert_eq!(k.as_str().parse::<TaskKind>().unwrap(), k);
            assert_eq!(serde_json::to_value(k).unwrap(), json!(k.as_str()));
        }
        assert!("bogus".parse::<TaskKind>().is_err());
    }

    #[test]
    fn every_kind_has_a_playbook_file() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ansible/playbooks");
        for k in TaskKind::ALL {
            assert!(dir.join(k.playbook()).is_file(), "missing playbook {}", k.playbook());
        }
    }

    #[test]
    fn upgrade_is_an_action_with_safe_defaults() {
        assert!(TaskKind::Upgrade.is_action());
        assert_eq!(TaskKind::Upgrade.category(), "action");
        assert!(!TaskKind::Upgrade.seed_periodic());
        assert!(TaskKind::ALL.iter().filter(|k| **k != TaskKind::Upgrade).all(|k| !k.is_action() && k.seed_periodic()));
        assert_eq!(
            TaskKind::Upgrade.sanitize_params(&Value::Null).unwrap(),
            json!({"refresh_cache": true, "autoremove": false, "reboot_if_required": false})
        );
        assert!(TaskKind::Upgrade.timeout().unwrap() >= std::time::Duration::from_secs(3600));
        let out = json!({"pkg_mgr": "apt", "upgraded": [{"name": "bash", "version": "5.2", "repo": "x"}],
                         "removed": [], "remaining": 0, "reboot_required": true, "rebooted": false, "boot_id": "b"});
        assert!(TaskKind::Upgrade.normalize_output(out).is_ok());
    }

    #[test]
    fn os_info_without_boot_id_still_parses() {
        let old = json!({"distribution": "Debian", "version": "12", "major_version": "12", "release": "bookworm",
                         "os_family": "Debian", "kernel": "6.1", "architecture": "x86_64", "hostname": "h",
                         "uptime_seconds": 5, "pkg_mgr": "apt"});
        assert_eq!(TaskKind::OsInfo.normalize_output(old).unwrap()["boot_id"], "");
    }

    #[test]
    fn sanitize_fills_defaults() {
        let p = TaskKind::Network.sanitize_params(&Value::Null).unwrap();
        assert_eq!(p, json!({"target_host": "1.1.1.1", "ping_count": 3, "check_port": 0}));
        assert_eq!(TaskKind::Cpu.sanitize_params(&json!({})).unwrap(), json!({}));
    }

    #[test]
    fn sanitize_rejects_unknown_and_injection() {
        assert!(TaskKind::Cpu.sanitize_params(&json!({"ansible_ssh_common_args": "-o ProxyCommand=x"})).is_err());
        assert!(TaskKind::Network.sanitize_params(&json!({"target_host": "-oProxy"})).is_err());
        assert!(TaskKind::Network.sanitize_params(&json!({"target_host": "a;rm -rf /"})).is_err());
        assert!(TaskKind::Network.sanitize_params(&json!({"check_port": 70000})).is_err());
        assert!(TaskKind::Logs.sanitize_params(&json!({"paths": ["relative/path"]})).is_err());
    }

    #[test]
    fn sanitize_coerces_types() {
        let p = TaskKind::Logs
            .sanitize_params(&json!({"paths": "/var/log/a\n\n /var/log/b ", "max_bytes": "4096"}))
            .unwrap();
        assert_eq!(p["paths"], json!(["/var/log/a", "/var/log/b"]));
        assert_eq!(p["max_bytes"], json!(4096));
        assert_eq!(p["journal"], json!(true));
        assert!(TaskKind::Updates.sanitize_params(&json!({"refresh_cache": "yes"})).is_err());
    }

    #[test]
    fn normalize_validates_output() {
        let ok = json!({"load1": 0.5, "load5": 0.4, "load15": 0.3, "cpu_count": 4, "running_procs": 1, "total_procs": 100});
        assert!(TaskKind::Cpu.normalize_output(ok).is_ok());
        assert!(TaskKind::Cpu.normalize_output(json!({"load1": "x"})).is_err());
        let net = json!({"target": "h", "transmitted": 3, "received": 0, "packet_loss_percent": 100.0,
                         "rtt_avg_ms": null, "reachable": false, "port": null, "port_open": null});
        assert!(TaskKind::Network.normalize_output(net).is_ok());
        let pkgs = json!({"count": 1, "packages": [{"name": "gpg-pubkey", "version": "1", "arch": null}]});
        assert_eq!(TaskKind::Packages.normalize_output(pkgs).unwrap()["packages"][0]["arch"], "");
    }
}
