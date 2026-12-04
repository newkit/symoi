//! Backup coverage: compares the guests and backup jobs of a Proxmox VE
//! cluster (latest `proxmox` result) with the backup groups on the monitored
//! Proxmox Backup Servers (latest `pbs` results). Runs inside the backend.
//!
//! Matching: PVE storage of type pbs → monitored PBS by certificate
//! fingerprint, then address / host name → datastore + namespace → group
//! `vm/<vmid>` or `ct/<vmid>`.

use crate::kinds::{
    BackupCoverageData, CoverageGuest, CoverageOrphan, CoverageStorage, CoverageTarget, PbsData, PbsGroup, ProxmoxData,
    PvePbsStorage,
};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};

/// A monitored Backup Server with its latest data.
pub struct PbsSource {
    pub server_id: i64,
    pub name: String,
    /// host name configured in Symoi
    pub hostname: String,
    pub data: PbsData,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoverageParams {
    pub max_age_hours: u64,
    pub report_not_in_job: bool,
    pub ignore_vmids: HashSet<u64>,
}

impl CoverageParams {
    pub fn from_value(v: &Value) -> Self {
        CoverageParams {
            max_age_hours: v.get("max_age_hours").and_then(Value::as_u64).unwrap_or(36),
            report_not_in_job: v.get("report_not_in_job").and_then(Value::as_bool).unwrap_or(true),
            ignore_vmids: v
                .get("ignore_vmids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().and_then(|s| s.parse().ok()).or_else(|| x.as_u64()))
                .collect(),
        }
    }
}

fn norm_fp(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

fn norm_host(s: &str) -> String {
    s.trim().trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase()
}

fn short(s: &str) -> &str {
    s.split('.').next().unwrap_or(s)
}

/// Which monitored PBS a PVE storage points to, and how it was matched.
fn match_pbs<'a>(st: &PvePbsStorage, sources: &'a [PbsSource]) -> Option<(&'a PbsSource, &'static str)> {
    if let Some(fp) = st.fingerprint.as_deref().filter(|f| !f.is_empty()) {
        if let Some(p) = sources.iter().find(|p| p.data.fingerprint.as_deref().is_some_and(|x| norm_fp(x) == norm_fp(fp))) {
            return Some((p, "fingerprint"));
        }
    }
    let server = norm_host(&st.server);
    if server.is_empty() {
        return None;
    }
    if let Some(p) = sources.iter().find(|p| p.data.addresses.iter().any(|a| norm_host(a) == server)) {
        return Some((p, "address"));
    }
    let is_ip = server.parse::<std::net::IpAddr>().is_ok();
    sources
        .iter()
        .find(|p| {
            let names = [norm_host(&p.hostname), norm_host(&p.data.hostname)];
            names.iter().any(|n| !n.is_empty() && (*n == server || (!is_ip && short(n) == short(&server))))
        })
        .map(|p| (p, if is_ip { "address" } else { "hostname" }))
}

/// Severity order of the guest states (higher = worse).
fn rank(state: &str) -> u8 {
    match state {
        "missing" => 6,
        "stale" => 5,
        "name_mismatch" => 4,
        "unmonitored" => 3,
        "other_storage" => 2,
        "ok" => 1,
        _ => 0,
    }
}

fn fmt_age(secs: i64) -> String {
    match secs {
        s if s < 7200 => format!("{} min", s / 60),
        s if s < 172_800 => format!("{} h", s / 3600),
        s => format!("{} days", s / 86_400),
    }
}

pub fn compute(pve: &ProxmoxData, sources: &[PbsSource], p: &CoverageParams, now: i64) -> BackupCoverageData {
    // storages
    let storages: Vec<(CoverageStorage, Option<&PbsSource>)> = pve
        .pbs_storages
        .iter()
        .filter(|s| !s.disabled)
        .map(|s| {
            let m = match_pbs(s, sources);
            let found = m.is_some_and(|(src, _)| src.data.datastores.iter().any(|d| d.name == s.datastore));
            (
                CoverageStorage {
                    storage: s.name.clone(),
                    server: s.server.clone(),
                    datastore: s.datastore.clone(),
                    namespace: s.namespace.clone(),
                    pbs_server_id: m.map(|(src, _)| src.server_id),
                    pbs_server: m.map(|(src, _)| src.name.clone()),
                    matched_by: m.map(|(_, how)| how.to_string()),
                    datastore_found: found,
                },
                m.map(|(src, _)| src),
            )
        })
        .collect();

    let group_of = |src: &PbsSource, store: &str, ns: &str, kind: &str, id: &str| -> Option<PbsGroup> {
        src.data.groups.iter().find(|g| g.store == store && g.ns == ns && g.kind == kind && g.id == id).cloned()
    };

    let mut guests = Vec::new();
    for g in &pve.guests {
        let Some(vmid) = g.vmid else { continue };
        let jobs: Vec<_> = pve.backup_jobs.iter().filter(|j| j.enabled && j.guests.contains(&vmid)).collect();
        let gkind = if g.kind == "lxc" { "ct" } else { "vm" };
        let group = format!("{gkind}/{vmid}");
        let mut targets: Vec<CoverageTarget> = Vec::new();
        for j in &jobs {
            let st_name = j.storage.clone().unwrap_or_default();
            let Some((st, src)) = storages.iter().find(|(s, _)| s.storage == st_name) else {
                targets.push(CoverageTarget {
                    storage: st_name,
                    pbs_server: None,
                    datastore: String::new(),
                    namespace: String::new(),
                    group: group.clone(),
                    state: "other_storage".into(),
                    last_backup: None,
                    count: 0,
                    comment: None,
                    verify_state: None,
                });
                continue;
            };
            if targets.iter().any(|t| t.storage == st.storage) {
                continue; // two jobs to the same storage
            }
            let mut t = CoverageTarget {
                storage: st.storage.clone(),
                pbs_server: st.pbs_server.clone(),
                datastore: st.datastore.clone(),
                namespace: st.namespace.clone(),
                group: group.clone(),
                state: "unmonitored".into(),
                last_backup: None,
                count: 0,
                comment: None,
                verify_state: None,
            };
            if let (Some(src), true) = (src, st.datastore_found) {
                match group_of(src, &st.datastore, &st.namespace, gkind, &vmid.to_string()) {
                    None => t.state = "missing".into(),
                    Some(pg) => {
                        let old = pg.last_backup.is_none_or(|ts| now - ts > p.max_age_hours as i64 * 3600);
                        // PVE writes the guest name as snapshot comment with the default notes template
                        let names_guest = j.notes_template.as_deref().is_some_and(|n| n.trim() == "{{guestname}}");
                        let mismatch = names_guest && pg.comment.as_deref().is_some_and(|c| !c.is_empty() && c != g.name);
                        t.state = if old { "stale" } else if mismatch { "name_mismatch" } else { "ok" }.into();
                        t.last_backup = pg.last_backup;
                        t.count = pg.count;
                        t.comment = pg.comment;
                        t.verify_state = pg.verify_state;
                    }
                }
            }
            targets.push(t);
        }
        let (state, message) = if p.ignore_vmids.contains(&vmid) {
            ("ignored".to_string(), "not checked (ignored)".to_string())
        } else if jobs.is_empty() {
            let m = if g.template { "template, in no backup job" } else { "in no backup job" };
            ("not_in_job".to_string(), m.to_string())
        } else {
            let worst = targets.iter().max_by_key(|t| rank(&t.state)).map(|t| t.state.clone()).unwrap_or_else(|| "ok".into());
            let w = targets.iter().find(|t| t.state == worst);
            let at = |t: &CoverageTarget| {
                format!("{}/{}{}", t.pbs_server.as_deref().unwrap_or(&t.storage), t.datastore,
                    if t.namespace.is_empty() { String::new() } else { format!(" (ns {})", t.namespace) })
            };
            let m = match (worst.as_str(), w) {
                ("missing", Some(t)) => format!("no backup group {} on {}", t.group, at(t)),
                ("stale", Some(t)) => match t.last_backup {
                    Some(ts) => format!("newest backup on {} is {} old", at(t), fmt_age(now - ts)),
                    None => format!("no snapshot in {} on {}", t.group, at(t)),
                },
                ("name_mismatch", Some(t)) => format!(
                    "backup {} on {} belongs to '{}' (VMID reused?)", t.group, at(t), t.comment.as_deref().unwrap_or("")
                ),
                ("unmonitored", Some(t)) => format!(
                    "backup target {} ({}) is not a monitored Proxmox Backup Server",
                    t.storage,
                    storages.iter().find(|(s, _)| s.storage == t.storage).map(|(s, _)| s.server.as_str()).unwrap_or("")
                ),
                ("other_storage", Some(t)) => format!("backed up to storage {} (not a Proxmox Backup Server)", t.storage),
                (_, Some(t)) => match t.last_backup {
                    Some(ts) => format!("newest backup {} old", fmt_age(now - ts)),
                    None => "ok".into(),
                },
                _ => String::new(),
            };
            (worst, m)
        };
        guests.push(CoverageGuest {
            vmid,
            name: g.name.clone(),
            kind: g.kind.clone(),
            node: g.node.clone(),
            template: g.template,
            jobs: jobs.iter().map(|j| j.comment.clone().filter(|c| !c.is_empty()).unwrap_or_else(|| j.id.clone())).collect(),
            state,
            message,
            targets,
        });
    }
    guests.sort_by_key(|g| g.vmid);

    // groups on the matched datastores without a guest of this cluster
    let vmids: HashSet<String> = pve.guests.iter().filter_map(|g| g.vmid).map(|v| v.to_string()).collect();
    let mut seen = BTreeSet::new();
    let mut orphans = Vec::new();
    for (st, src) in &storages {
        let Some(src) = src else { continue };
        if !seen.insert((src.server_id, st.datastore.clone(), st.namespace.clone())) {
            continue;
        }
        for g in src.data.groups.iter().filter(|g| g.store == st.datastore && g.ns == st.namespace) {
            if (g.kind == "vm" || g.kind == "ct") && !vmids.contains(&g.id) {
                orphans.push(CoverageOrphan {
                    pbs_server: src.name.clone(),
                    datastore: g.store.clone(),
                    namespace: g.ns.clone(),
                    group: format!("{}/{}", g.kind, g.id),
                    last_backup: g.last_backup,
                    count: g.count,
                    comment: g.comment.clone(),
                    size_bytes: g.size_bytes,
                });
            }
        }
    }

    BackupCoverageData {
        node: pve.node.clone(),
        cluster_name: pve.cluster_name.clone(),
        error: pve.error.clone(),
        max_age_hours: p.max_age_hours,
        report_not_in_job: p.report_not_in_job,
        storages: storages.into_iter().map(|(s, _)| s).collect(),
        guests,
        orphans,
    }
}

/// One line per state for the run log.
pub fn summary(d: &BackupCoverageData) -> String {
    let mut counts = std::collections::BTreeMap::new();
    for g in &d.guests {
        *counts.entry(g.state.as_str()).or_insert(0) += 1;
    }
    let mut out = format!("{} guests:", d.guests.len());
    for (k, v) in counts {
        out.push_str(&format!(" {k}={v}"));
    }
    for s in &d.storages {
        out.push_str(&format!(
            "\nstorage {} → {} ({}): {}",
            s.storage,
            s.server,
            s.datastore,
            match (&s.pbs_server, &s.matched_by) {
                (Some(p), Some(m)) => format!("{p} (by {m}){}", if s.datastore_found { "" } else { ", datastore not found" }),
                _ => "not a monitored Proxmox Backup Server".into(),
            }
        ));
    }
    if !d.orphans.is_empty() {
        out.push_str(&format!("\n{} backup groups without a guest in this cluster", d.orphans.len()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_796_400_000;

    fn pve() -> ProxmoxData {
        serde_json::from_value(json!({
            "available": true, "error": null, "version": "9.1", "node": "n1", "cluster_name": "c", "quorate": true,
            "nodes": [], "storages": [], "backups": [],
            "guests": [
                {"vmid": 100, "name": "web", "kind": "qemu", "node": "n1", "status": "running", "template": false,
                 "cpu_percent": null, "maxcpu": null, "mem_bytes": null, "maxmem_bytes": null, "uptime_seconds": null},
                {"vmid": 101, "name": "db", "kind": "qemu", "node": "n2", "status": "running", "template": false,
                 "cpu_percent": null, "maxcpu": null, "mem_bytes": null, "maxmem_bytes": null, "uptime_seconds": null},
                {"vmid": 102, "name": "newname", "kind": "qemu", "node": "n1", "status": "running", "template": false,
                 "cpu_percent": null, "maxcpu": null, "mem_bytes": null, "maxmem_bytes": null, "uptime_seconds": null},
                {"vmid": 200, "name": "dns", "kind": "lxc", "node": "n1", "status": "running", "template": false,
                 "cpu_percent": null, "maxcpu": null, "mem_bytes": null, "maxmem_bytes": null, "uptime_seconds": null},
                {"vmid": 300, "name": "tpl", "kind": "qemu", "node": "n1", "status": "stopped", "template": true,
                 "cpu_percent": null, "maxcpu": null, "mem_bytes": null, "maxmem_bytes": null, "uptime_seconds": null},
                {"vmid": 301, "name": "scratch", "kind": "qemu", "node": "n1", "status": "stopped", "template": false,
                 "cpu_percent": null, "maxcpu": null, "mem_bytes": null, "maxmem_bytes": null, "uptime_seconds": null}
            ],
            "pbs_storages": [
                {"name": "backup", "server": "10.0.0.9", "datastore": "store1", "namespace": "",
                 "fingerprint": "AA:BB", "username": "root@pam", "disabled": false}
            ],
            "backup_jobs": [
                {"id": "job1", "comment": "nightly", "enabled": true, "schedule": "21:00", "storage": "backup",
                 "next_run": null, "notes_template": "{{guestname}}", "guests": [100, 101, 102, 200], "error": null},
                {"id": "job2", "comment": null, "enabled": false, "schedule": "21:00", "storage": "backup",
                 "next_run": null, "notes_template": null, "guests": [301], "error": null}
            ],
            "not_backed_up": []
        }))
        .unwrap()
    }

    fn group(kind: &str, id: &str, age_h: i64, comment: &str) -> Value {
        json!({"store": "store1", "ns": "", "kind": kind, "id": id, "count": 3, "last_backup": NOW - age_h * 3600,
               "size_bytes": 1000, "comment": comment, "owner": "root@pam", "verify_state": null})
    }

    fn pbs(fingerprint: &str, addresses: &[&str], groups: Vec<Value>) -> PbsSource {
        PbsSource {
            server_id: 7,
            name: "pbs1".into(),
            hostname: "pbs1.example.com".into(),
            data: serde_json::from_value(json!({
                "available": true, "error": null, "version": "4.1", "hostname": "pbs1.example.com",
                "addresses": addresses, "fingerprint": fingerprint, "subscription": null,
                "datastores": [{"name": "store1", "total_bytes": 1, "used_bytes": 1, "avail_bytes": 0,
                    "estimated_full": null, "maintenance": null, "mount_status": null, "error": null, "gc_state": null,
                    "gc_last_run": null, "gc_next_run": null, "gc_schedule": null, "gc_removed_bytes": null, "gc_pending_bytes": null}],
                "jobs": [], "groups": groups, "failed_tasks": []
            }))
            .unwrap(),
        }
    }

    fn params() -> CoverageParams {
        CoverageParams::from_value(&json!({}))
    }

    #[test]
    fn states_per_guest() {
        let src = pbs("aa:bb", &["10.0.0.99"], vec![
            group("vm", "100", 10, "web"),
            group("vm", "101", 50, "db"),
            group("vm", "102", 5, "oldname"),
            group("vm", "999", 5, "gone"),
        ]);
        let d = compute(&pve(), &[src], &params(), NOW);
        assert_eq!(d.storages[0].matched_by.as_deref(), Some("fingerprint"), "case-insensitive fingerprint");
        assert!(d.storages[0].datastore_found);
        let st = |id: u64| d.guests.iter().find(|g| g.vmid == id).unwrap().state.as_str();
        assert_eq!(st(100), "ok");
        assert_eq!(st(101), "stale");
        assert_eq!(st(102), "name_mismatch");
        assert_eq!(st(200), "missing", "ct/200 does not exist");
        assert_eq!(st(300), "not_in_job");
        assert_eq!(st(301), "not_in_job", "only in a disabled job");
        assert!(d.guests.iter().find(|g| g.vmid == 200).unwrap().message.contains("ct/200"));
        assert_eq!(d.orphans.len(), 1);
        assert_eq!(d.orphans[0].group, "vm/999");
    }

    #[test]
    fn matching_by_address_and_hostname() {
        let src = pbs("cc:dd", &["10.0.0.9"], vec![]);
        let d = compute(&pve(), &[src], &params(), NOW);
        assert_eq!(d.storages[0].matched_by.as_deref(), Some("address"));
        let mut p = pve();
        p.pbs_storages[0].server = "PBS1".into();
        p.pbs_storages[0].fingerprint = None;
        let d = compute(&p, &[pbs("cc:dd", &[], vec![])], &params(), NOW);
        assert_eq!(d.storages[0].matched_by.as_deref(), Some("hostname"), "short name of the configured host name");
        // no monitored PBS: unmonitored, not missing
        let d = compute(&pve(), &[], &params(), NOW);
        assert_eq!(d.storages[0].pbs_server, None);
        assert_eq!(d.guests.iter().find(|g| g.vmid == 100).unwrap().state, "unmonitored");
    }

    #[test]
    fn ignored_and_params() {
        let p = CoverageParams::from_value(&json!({"max_age_hours": 100, "ignore_vmids": ["200"], "report_not_in_job": false}));
        assert!(!p.report_not_in_job);
        let src = pbs("aa:bb", &[], vec![group("vm", "100", 10, "web"), group("vm", "101", 50, "db")]);
        let d = compute(&pve(), &[src], &p, NOW);
        let st = |id: u64| d.guests.iter().find(|g| g.vmid == id).unwrap().state.clone();
        assert_eq!(st(101), "ok", "within 100 hours");
        assert_eq!(st(200), "ignored");
        // a different namespace does not count
        let mut pv = pve();
        pv.pbs_storages[0].namespace = "prod".into();
        let src = pbs("aa:bb", &[], vec![group("vm", "100", 10, "web")]);
        assert_eq!(compute(&pv, &[src], &params(), NOW).guests[0].state, "missing");
    }
}
