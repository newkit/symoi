//! Pure status evaluation: latest collected data + settings => color + issues.

use crate::{
    kinds::{
        CpuData, DiskData, IoPressureData, LogAnalysisData, LogsData, MemoryData, NetworkData, OsInfoData, TaskKind,
        UpdatesData, UpgradeData,
    },
    settings::Settings,
};
use chrono::{DateTime, Utc};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Mute category meaning "all alarms of the server".
pub const MUTE_ALL: &str = "*";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusColor {
    Green,
    Yellow,
    Red,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IssueSeverity {
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Issue {
    pub severity: IssueSeverity,
    pub category: String,
    pub message: String,
    /// Muted issues are reported but do not influence the status color.
    pub muted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Summary {
    pub os: Option<String>,
    pub cpu_load_per_core: Option<f64>,
    pub mem_used_percent: Option<f64>,
    pub disk_max_used_percent: Option<f64>,
    pub io_some_avg60: Option<f64>,
    pub network_reachable: Option<bool>,
    pub upgradable_count: Option<usize>,
    pub removable_count: Option<usize>,
    pub log_errors: Option<i64>,
    pub log_warnings: Option<i64>,
    /// severity of the latest LLM log analysis (ok | warning | critical)
    pub log_analysis: Option<String>,
}

#[derive(Debug, Clone)]
pub struct StatusInput<'a> {
    pub enabled: bool,
    pub now: DateTime<Utc>,
    /// Last successful run of any task.
    pub last_contact: Option<DateTime<Utc>>,
    /// Set when the most recent finished run could not reach the server.
    pub unreachable: Option<String>,
    /// Kinds whose most recent run failed (not counting unreachable), with error.
    pub failed_runs: Vec<(TaskKind, String)>,
    /// Latest result data per kind.
    pub latest: &'a HashMap<TaskKind, Value>,
    /// Actively muted issue categories (`MUTE_ALL` mutes everything).
    pub muted: &'a HashSet<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Evaluation {
    pub status: StatusColor,
    pub issues: Vec<Issue>,
    pub summary: Summary,
}

fn get<T: DeserializeOwned>(latest: &HashMap<TaskKind, Value>, k: TaskKind) -> Option<T> {
    latest.get(&k).and_then(|v| serde_json::from_value(v.clone()).ok())
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn human_duration(secs: i64) -> String {
    match secs {
        s if s < 120 => format!("{s}s"),
        s if s < 7200 => format!("{} min", s / 60),
        s if s < 172_800 => format!("{} h", s / 3600),
        s => format!("{} days", s / 86_400),
    }
}

pub fn evaluate(s: &Settings, input: &StatusInput) -> Evaluation {
    let mut issues: Vec<Issue> = Vec::new();
    let mut push = |sev: IssueSeverity, cat: &str, msg: String| {
        issues.push(Issue { severity: sev, category: cat.into(), message: msg, muted: false })
    };
    let mut summary = Summary::default();
    let latest = input.latest;

    // ---- contact ----
    if let Some(err) = &input.unreachable {
        push(IssueSeverity::Critical, "contact", format!("Server unreachable: {err}"));
    }
    if let Some(t) = input.last_contact {
        let age = (input.now - t).num_seconds();
        if age > s.stale_after_seconds {
            push(IssueSeverity::Critical, "contact", format!("No successful contact for {}", human_duration(age)));
        }
    }

    // ---- health ----
    if let Some(cpu) = get::<CpuData>(latest, TaskKind::Cpu) {
        let per_core = round1_2(cpu.load5 / f64::from(cpu.cpu_count.max(1)));
        summary.cpu_load_per_core = Some(per_core);
        let msg = || format!("CPU load {:.2} per core (load5 {:.2} on {} CPUs)", per_core, cpu.load5, cpu.cpu_count);
        if per_core >= s.cpu_load_crit {
            push(IssueSeverity::Critical, "cpu", msg());
        } else if per_core >= s.cpu_load_warn {
            push(IssueSeverity::Warning, "cpu", msg());
        }
    }
    if let Some(mem) = get::<MemoryData>(latest, TaskKind::Memory) {
        summary.mem_used_percent = Some(mem.mem_used_percent);
        let msg = || format!("Memory usage {:.1}%", mem.mem_used_percent);
        if mem.mem_used_percent >= s.memory_crit {
            push(IssueSeverity::Critical, "memory", msg());
        } else if mem.mem_used_percent >= s.memory_warn {
            push(IssueSeverity::Warning, "memory", msg());
        }
    }
    if let Some(disk) = get::<DiskData>(latest, TaskKind::Disk) {
        summary.disk_max_used_percent =
            disk.filesystems.iter().filter(|f| f.size_kb > 0).map(|f| f.used_percent).reduce(f64::max);
        for fs in disk.filesystems.iter().filter(|f| f.size_kb > 0) {
            let msg = || format!("Filesystem {} is {:.1}% full", fs.mount, fs.used_percent);
            if fs.used_percent >= s.disk_crit {
                push(IssueSeverity::Critical, "disk", msg());
            } else if fs.used_percent >= s.disk_warn {
                push(IssueSeverity::Warning, "disk", msg());
            }
        }
    }
    if let Some(io) = get::<IoPressureData>(latest, TaskKind::IoPressure) {
        if let (true, Some(some)) = (io.available, io.some.as_ref()) {
            summary.io_some_avg60 = Some(some.avg60);
            let msg = || format!("IO pressure: tasks stalled on IO {:.1}% of the time (avg60)", some.avg60);
            if some.avg60 >= s.io_pressure_crit {
                push(IssueSeverity::Critical, "io_pressure", msg());
            } else if some.avg60 >= s.io_pressure_warn {
                push(IssueSeverity::Warning, "io_pressure", msg());
            }
        }
    }
    if let Some(net) = get::<NetworkData>(latest, TaskKind::Network) {
        summary.network_reachable = Some(net.reachable && net.port_open != Some(false));
        if !net.reachable {
            push(IssueSeverity::Critical, "network", format!("Target {} is not reachable", net.target));
        } else {
            if let (Some(port), Some(false)) = (net.port, net.port_open) {
                push(IssueSeverity::Critical, "network", format!("TCP port {port} on {} is not reachable", net.target));
            }
            if net.packet_loss_percent > 0.0 && net.received > 0 {
                push(
                    IssueSeverity::Warning,
                    "network",
                    format!("{}% packet loss to {}", round1(net.packet_loss_percent), net.target),
                );
            }
        }
    }

    // ---- status ----
    if let Some(os) = get::<OsInfoData>(latest, TaskKind::OsInfo) {
        summary.os = Some(format!("{} {}", os.distribution, os.version).trim().to_string());
    }
    if let Some(up) = get::<UpdatesData>(latest, TaskKind::Updates) {
        summary.upgradable_count = Some(up.upgradable.len());
        summary.removable_count = Some(up.removable.len());
        if !up.upgradable.is_empty() {
            push(IssueSeverity::Warning, "updates", format!("{} package(s) can be upgraded", up.upgradable.len()));
        }
        if !up.removable.is_empty() {
            push(IssueSeverity::Warning, "updates", format!("{} package(s) can be removed", up.removable.len()));
        }
    }
    if let Some(logs) = get::<LogsData>(latest, TaskKind::Logs) {
        let errors: i64 = logs.files.iter().map(|f| i64::from(f.error_count)).sum();
        let warnings: i64 = logs.files.iter().map(|f| i64::from(f.warning_count)).sum();
        summary.log_errors = Some(errors);
        summary.log_warnings = Some(warnings);
        if errors > 0 {
            let files = logs.files.iter().filter(|f| f.error_count > 0).count();
            push(IssueSeverity::Warning, "logs", format!("{errors} error line(s) in {files} log file(s)"));
        }
    }

    // LLM log analysis verdict
    if let Some(a) = get::<LogAnalysisData>(latest, TaskKind::LogAnalysis) {
        summary.log_analysis = Some(a.severity.clone());
        let short: String = a.summary.chars().take(200).collect();
        let n = a.findings.iter().filter(|f| f.severity != "info").count();
        let msg = format!("Log analysis ({n} finding{}): {short}", if n == 1 { "" } else { "s" });
        match a.severity.as_str() {
            "critical" => push(IssueSeverity::Critical, "log_analysis", msg),
            "warning" => push(IssueSeverity::Warning, "log_analysis", msg),
            _ => {}
        }
    }

    // last server update needs a reboot – until a new boot id is reported
    if let Some(up) = get::<UpgradeData>(latest, TaskKind::Upgrade) {
        let os_boot = get::<OsInfoData>(latest, TaskKind::OsInfo).map(|o| o.boot_id).unwrap_or_default();
        let rebooted_since = !os_boot.is_empty() && !up.boot_id.is_empty() && os_boot != up.boot_id;
        if up.reboot_required && !rebooted_since {
            push(IssueSeverity::Warning, "upgrade", "Reboot required to complete the last server update".into());
        }
    }

    for (kind, err) in &input.failed_runs {
        push(IssueSeverity::Warning, kind.as_str(), format!("Last {} run failed: {err}", kind.label()));
    }

    // ---- mutes ----
    let mute_all = input.muted.contains(MUTE_ALL);
    for i in &mut issues {
        i.muted = mute_all || input.muted.contains(&i.category);
    }
    let active = || issues.iter().filter(|i| !i.muted);

    // ---- color ----
    let status = if !input.enabled {
        StatusColor::Unknown
    } else if active().any(|i| i.severity == IssueSeverity::Critical) {
        StatusColor::Red
    } else if input.last_contact.is_none() {
        StatusColor::Unknown
    } else if active().next().is_some() {
        StatusColor::Yellow
    } else {
        StatusColor::Green
    };
    // Active before muted, criticals first
    issues.sort_by_key(|i| (i.muted, i.severity != IssueSeverity::Critical));
    Evaluation { status, issues, summary }
}

fn round1_2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use serde_json::json;

    fn eval(latest: HashMap<TaskKind, Value>) -> Evaluation {
        eval_with(latest, |_| {})
    }

    fn eval_with(latest: HashMap<TaskKind, Value>, f: impl FnOnce(&mut StatusInput)) -> Evaluation {
        eval_muted(latest, &[], f)
    }

    fn eval_muted(latest: HashMap<TaskKind, Value>, muted: &[&str], f: impl FnOnce(&mut StatusInput)) -> Evaluation {
        let muted: HashSet<String> = muted.iter().map(|s| s.to_string()).collect();
        let now = Utc::now();
        let mut input = StatusInput {
            enabled: true,
            now,
            last_contact: Some(now - Duration::seconds(60)),
            unreachable: None,
            failed_runs: vec![],
            latest: &latest,
            muted: &muted,
        };
        f(&mut input);
        evaluate(&Settings::default(), &input)
    }

    fn one(kind: TaskKind, v: Value) -> HashMap<TaskKind, Value> {
        HashMap::from([(kind, v)])
    }

    fn cpu(load5: f64, cpus: u32) -> Value {
        json!({"load1": load5, "load5": load5, "load15": load5, "cpu_count": cpus, "running_procs": 1, "total_procs": 100})
    }

    fn mem(pct: f64) -> Value {
        json!({"mem_total_kb": 1000, "mem_available_kb": 100, "mem_used_percent": pct,
               "swap_total_kb": 0, "swap_free_kb": 0, "swap_used_percent": 0.0})
    }

    fn disk(pct: f64) -> Value {
        json!({"filesystems": [{"device": "/dev/sda1", "fstype": "xfs", "size_kb": 1000, "used_kb": 500,
                                "available_kb": 500, "used_percent": pct, "mount": "/"}]})
    }

    fn io(avg60: f64) -> Value {
        json!({"available": true, "some": {"avg10": 0.0, "avg60": avg60, "avg300": 0.0, "total": 1}, "full": null})
    }

    fn net(received: u32, loss: f64, port_open: Option<bool>) -> Value {
        json!({"target": "1.1.1.1", "transmitted": 3, "received": received, "packet_loss_percent": loss,
               "rtt_avg_ms": 1.0, "reachable": received > 0 || port_open == Some(true),
               "port": port_open.map(|_| 443), "port_open": port_open})
    }

    #[test]
    fn healthy_server_is_green() {
        let latest = HashMap::from([
            (TaskKind::Cpu, cpu(0.5, 4)),
            (TaskKind::Memory, mem(40.0)),
            (TaskKind::Disk, disk(50.0)),
            (TaskKind::IoPressure, io(0.5)),
            (TaskKind::Network, net(3, 0.0, None)),
            (TaskKind::Updates, json!({"pkg_mgr": "dnf", "upgradable": [], "removable": []})),
            (TaskKind::OsInfo, json!({"distribution": "Fedora", "version": "42", "major_version": "42", "release": "",
                "os_family": "RedHat", "kernel": "6.1", "architecture": "x86_64", "hostname": "h",
                "uptime_seconds": 10, "pkg_mgr": "dnf"})),
        ]);
        let e = eval(latest);
        assert_eq!(e.status, StatusColor::Green, "{:?}", e.issues);
        assert_eq!(e.summary.os.as_deref(), Some("Fedora 42"));
        assert_eq!(e.summary.cpu_load_per_core, Some(0.13));
        assert_eq!(e.summary.network_reachable, Some(true));
    }

    #[test]
    fn cpu_thresholds() {
        assert_eq!(eval(one(TaskKind::Cpu, cpu(3.0, 4))).status, StatusColor::Green);
        assert_eq!(eval(one(TaskKind::Cpu, cpu(5.0, 4))).status, StatusColor::Yellow);
        assert_eq!(eval(one(TaskKind::Cpu, cpu(9.0, 4))).status, StatusColor::Red);
    }

    #[test]
    fn memory_thresholds() {
        assert_eq!(eval(one(TaskKind::Memory, mem(80.0))).status, StatusColor::Green);
        assert_eq!(eval(one(TaskKind::Memory, mem(90.0))).status, StatusColor::Yellow);
        assert_eq!(eval(one(TaskKind::Memory, mem(97.0))).status, StatusColor::Red);
    }

    #[test]
    fn disk_thresholds() {
        assert_eq!(eval(one(TaskKind::Disk, disk(70.0))).status, StatusColor::Green);
        assert_eq!(eval(one(TaskKind::Disk, disk(85.0))).status, StatusColor::Yellow);
        let e = eval(one(TaskKind::Disk, disk(95.0)));
        assert_eq!(e.status, StatusColor::Red);
        assert!(e.issues[0].message.contains("Filesystem / is 95.0% full"));
    }

    #[test]
    fn io_pressure_thresholds() {
        assert_eq!(eval(one(TaskKind::IoPressure, io(2.0))).status, StatusColor::Green);
        assert_eq!(eval(one(TaskKind::IoPressure, io(15.0))).status, StatusColor::Yellow);
        assert_eq!(eval(one(TaskKind::IoPressure, io(30.0))).status, StatusColor::Red);
        let unavailable = json!({"available": false, "some": null, "full": null});
        assert_eq!(eval(one(TaskKind::IoPressure, unavailable)).status, StatusColor::Green);
    }

    #[test]
    fn network_rules() {
        assert_eq!(eval(one(TaskKind::Network, net(3, 0.0, None))).status, StatusColor::Green);
        assert_eq!(eval(one(TaskKind::Network, net(2, 33.3, None))).status, StatusColor::Yellow);
        assert_eq!(eval(one(TaskKind::Network, net(0, 100.0, None))).status, StatusColor::Red);
        assert_eq!(eval(one(TaskKind::Network, net(3, 0.0, Some(false)))).status, StatusColor::Red);
        // ICMP blocked but TCP port reachable => fine
        assert_eq!(eval(one(TaskKind::Network, net(0, 100.0, Some(true)))).status, StatusColor::Green);
    }

    #[test]
    fn updates_need_attention() {
        let v = json!({"pkg_mgr": "apt", "upgradable": [{"name": "bash", "version": "5.2", "repo": "x"}], "removable": []});
        let e = eval(one(TaskKind::Updates, v));
        assert_eq!(e.status, StatusColor::Yellow);
        assert_eq!(e.summary.upgradable_count, Some(1));
        let v = json!({"pkg_mgr": "apt", "upgradable": [], "removable": ["old-kernel"]});
        assert_eq!(eval(one(TaskKind::Updates, v)).status, StatusColor::Yellow);
    }

    #[test]
    fn log_errors_need_attention() {
        let v = json!({"files": [{"path": "/var/log/messages", "exists": true, "size": 10, "truncated": false,
                                  "log_file_id": 1, "error": null, "error_count": 3, "warning_count": 5}]});
        let e = eval(one(TaskKind::Logs, v));
        assert_eq!(e.status, StatusColor::Yellow);
        assert_eq!(e.summary.log_errors, Some(3));
        let v = json!({"files": [{"path": "/var/log/messages", "exists": true, "size": 10, "truncated": false,
                                  "log_file_id": 1, "error": null, "error_count": 0, "warning_count": 5}]});
        assert_eq!(eval(one(TaskKind::Logs, v)).status, StatusColor::Green);
    }

    #[test]
    fn contact_rules() {
        let none = HashMap::new();
        // never contacted
        assert_eq!(eval_with(none.clone(), |i| i.last_contact = None).status, StatusColor::Unknown);
        // stale
        let e = eval_with(none.clone(), |i| i.last_contact = Some(i.now - Duration::hours(2)));
        assert_eq!(e.status, StatusColor::Red);
        assert_eq!(e.issues[0].category, "contact");
        // unreachable right now
        let e = eval_with(none.clone(), |i| i.unreachable = Some("Connection refused".into()));
        assert_eq!(e.status, StatusColor::Red);
        // never contacted and unreachable => red, not unknown
        let e = eval_with(none.clone(), |i| {
            i.last_contact = None;
            i.unreachable = Some("timeout".into());
        });
        assert_eq!(e.status, StatusColor::Red);
        // disabled
        assert_eq!(eval_with(none, |i| i.enabled = false).status, StatusColor::Unknown);
    }

    #[test]
    fn failed_run_is_warning_and_criticals_sort_first() {
        let e = eval_with(one(TaskKind::Disk, disk(95.0)), |i| {
            i.failed_runs = vec![(TaskKind::Packages, "boom".into())]
        });
        assert_eq!(e.status, StatusColor::Red);
        assert_eq!(e.issues[0].severity, IssueSeverity::Critical);
        assert_eq!(e.issues[1].message, "Last Installed packages run failed: boom");
    }

    #[test]
    fn muted_issues_do_not_affect_color() {
        let latest = HashMap::from([
            (TaskKind::Disk, disk(95.0)),
            (TaskKind::Updates, json!({"pkg_mgr": "apt", "upgradable": [{"name": "a", "version": "1", "repo": "r"}], "removable": []})),
        ]);
        let e = eval_muted(latest.clone(), &["disk"], |_| {});
        assert_eq!(e.status, StatusColor::Yellow, "disk muted, updates still warn");
        assert_eq!(e.issues.len(), 2, "muted issues are still reported");
        assert!(!e.issues[0].muted && e.issues[0].category == "updates", "active issues sort first");
        assert!(e.issues[1].muted && e.issues[1].category == "disk");

        let e = eval_muted(latest.clone(), &["disk", "updates"], |_| {});
        assert_eq!(e.status, StatusColor::Green);

        let e = eval_muted(latest, &[MUTE_ALL], |_| {});
        assert_eq!(e.status, StatusColor::Green);
        assert!(e.issues.iter().all(|i| i.muted));
    }

    #[test]
    fn muting_contact_hides_unreachable_but_never_contacted_stays_unknown() {
        let e = eval_muted(HashMap::new(), &["contact"], |i| i.unreachable = Some("refused".into()));
        assert_eq!(e.status, StatusColor::Green);
        let e = eval_muted(HashMap::new(), &[MUTE_ALL], |i| {
            i.last_contact = None;
            i.unreachable = Some("refused".into());
        });
        assert_eq!(e.status, StatusColor::Unknown);
    }

    fn upgrade(reboot_required: bool, boot_id: &str) -> Value {
        json!({"pkg_mgr": "apt", "upgraded": [], "removed": [], "remaining": 0,
               "reboot_required": reboot_required, "rebooted": false, "boot_id": boot_id})
    }

    fn os_info(boot_id: &str) -> Value {
        json!({"distribution": "Debian", "version": "12", "major_version": "12", "release": "", "os_family": "Debian",
               "kernel": "6.1", "architecture": "x86_64", "hostname": "h", "uptime_seconds": 5, "pkg_mgr": "apt",
               "boot_id": boot_id})
    }

    #[test]
    fn reboot_required_after_upgrade_until_reboot() {
        // no reboot needed
        assert_eq!(eval(one(TaskKind::Upgrade, upgrade(false, "a"))).status, StatusColor::Green);
        // reboot needed, same boot
        let e = eval(HashMap::from([(TaskKind::Upgrade, upgrade(true, "a")), (TaskKind::OsInfo, os_info("a"))]));
        assert_eq!(e.status, StatusColor::Yellow);
        assert_eq!(e.issues[0].category, "upgrade");
        // rebooted since (new boot id) => fine
        let e = eval(HashMap::from([(TaskKind::Upgrade, upgrade(true, "a")), (TaskKind::OsInfo, os_info("b"))]));
        assert_eq!(e.status, StatusColor::Green);
        // unknown boot id (old os_info data) => still warn
        let e = eval(HashMap::from([(TaskKind::Upgrade, upgrade(true, "a")), (TaskKind::OsInfo, os_info(""))]));
        assert_eq!(e.status, StatusColor::Yellow);
    }

    fn analysis(severity: &str) -> Value {
        json!({"period_hours": 24, "from": "a", "to": "b", "provider": "anthropic", "model": "m", "files": ["/var/log/syslog"],
               "input_lines": 10, "input_chars": 100, "truncated": false, "severity": severity,
               "summary": "Repeated SSH brute-force attempts from 203.0.113.7.",
               "findings": [{"severity": severity.replace("ok", "info"), "title": "t", "description": "d", "evidence": [], "recommendation": "r"}],
               "input_tokens": 1, "output_tokens": 1})
    }

    #[test]
    fn log_analysis_verdict_drives_status() {
        assert_eq!(eval(one(TaskKind::LogAnalysis, analysis("ok"))).status, StatusColor::Green);
        let e = eval(one(TaskKind::LogAnalysis, analysis("warning")));
        assert_eq!(e.status, StatusColor::Yellow);
        assert_eq!(e.issues[0].category, "log_analysis");
        assert!(e.issues[0].message.starts_with("Log analysis (1 finding): Repeated SSH"));
        assert_eq!(e.summary.log_analysis.as_deref(), Some("warning"));
        assert_eq!(eval(one(TaskKind::LogAnalysis, analysis("critical"))).status, StatusColor::Red);
        // mutable like every other category
        assert_eq!(eval_muted(one(TaskKind::LogAnalysis, analysis("critical")), &["log_analysis"], |_| {}).status, StatusColor::Green);
    }
}
