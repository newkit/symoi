//! Integration tests for every task playbook.
//!
//! Each test runs the real playbook from `ansible/playbooks` through the
//! backend's ansible runner against localhost (`ansible_connection=local`),
//! validates the JSON output with the same typed structs the backend uses
//! when storing results and checks the values for plausibility.
//!
//! Requires `ansible-playbook` in PATH; tests are skipped otherwise.

use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::{path::PathBuf, process::Command, time::Duration};
use symoai::{
    ansible::{Outcome, Runner, Target},
    kinds::*,
};

fn ansible_available() -> bool {
    let ok = Command::new("ansible-playbook").arg("--version").output().is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("ansible-playbook not found – skipping playbook test");
    }
    ok
}

fn runner() -> Runner {
    Runner {
        bin: "ansible-playbook".into(),
        playbook_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ansible/playbooks"),
        timeout: Duration::from_secs(600),
        host_key_checking: false,
    }
}

async fn run_kind(kind: TaskKind, params: Value) -> (Outcome, Value) {
    let params = kind.sanitize_params(&params).expect("valid params");
    let outcome = runner().run(&kind.playbook(), &Target::local(), &params).await.expect("runner error");
    assert!(outcome.success, "{} playbook failed: {:?}\n{}", kind, outcome.error, outcome.output);
    let normalized = kind
        .normalize_output(outcome.result.clone().unwrap())
        .unwrap_or_else(|e| panic!("{kind}: {e}\n{:?}", outcome.result));
    (outcome, normalized)
}

async fn run_typed<T: DeserializeOwned>(kind: TaskKind, params: Value) -> T {
    let (_, v) = run_kind(kind, params).await;
    serde_json::from_value(v).unwrap()
}

#[tokio::test]
async fn ping_playbook() {
    if !ansible_available() {
        return;
    }
    let o = runner().run("ping.yml", &Target::local(), &json!({})).await.unwrap();
    assert!(o.success, "{}", o.output);
    assert_eq!(o.result.unwrap(), json!({"pong": true}));
}

#[tokio::test]
async fn cpu_playbook() {
    if !ansible_available() {
        return;
    }
    let d: CpuData = run_typed(TaskKind::Cpu, json!({})).await;
    assert!(d.cpu_count >= 1);
    assert!(d.load1 >= 0.0 && d.load5 >= 0.0 && d.load15 >= 0.0);
    assert!(d.total_procs >= d.running_procs && d.total_procs > 0);
}

#[tokio::test]
async fn memory_playbook() {
    if !ansible_available() {
        return;
    }
    let d: MemoryData = run_typed(TaskKind::Memory, json!({})).await;
    assert!(d.mem_total_kb > 0);
    assert!(d.mem_available_kb <= d.mem_total_kb);
    assert!((0.0..=100.0).contains(&d.mem_used_percent));
    assert!((0.0..=100.0).contains(&d.swap_used_percent));
}

#[tokio::test]
async fn io_pressure_playbook() {
    if !ansible_available() {
        return;
    }
    let d: IoPressureData = run_typed(TaskKind::IoPressure, json!({})).await;
    let psi = std::path::Path::new("/proc/pressure/io").exists();
    if psi {
        assert_eq!(d.method, "psi", "{d:?}");
        assert!(d.available);
        let some = d.some.as_ref().expect("some line");
        assert!((0.0..=100.0).contains(&some.avg60));
        // fast path: no fallback sampling next to PSI
        assert!(d.iowait_pct.is_none() && d.devices.is_empty(), "{d:?}");
    } else {
        assert!(d.some.is_none() && d.full.is_none());
        assert_io_fallback(&d);
    }
}

/// Mirrors the playbook's device filter: top-level /sys/block entries
/// without loop/ram/zram/cdrom noise (empty when /sys is unavailable).
fn whole_disks() -> Vec<String> {
    let Ok(rd) = std::fs::read_dir("/sys/block") else { return Vec::new() };
    let noise = |n: &str| {
        ["loop", "ram", "zram", "sr", "fd"].iter().any(|p| {
            n.strip_prefix(p)
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        })
    };
    let mut names: Vec<String> = rd
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !noise(n))
        .collect();
    names.sort();
    names
}

/// Check the fallback result against the interfaces this machine exposes.
fn assert_io_fallback(d: &IoPressureData) {
    if std::fs::read_to_string("/proc/stat").is_ok() {
        assert_eq!(d.method, "iowait", "{d:?}");
        let pct = d.iowait_pct.expect("iowait_pct sampled");
        assert!((0.0..=100.0).contains(&pct), "{pct}");
    } else {
        assert_ne!(d.method, "iowait");
        assert!(d.iowait_pct.is_none());
    }
    let disks = whole_disks();
    if disks.is_empty() {
        // no /sys/block: the playbook cannot tell partitions from disks
        assert!(d.devices.iter().all(|dev| (0.0..=100.0).contains(&dev.util_pct)), "{d:?}");
    } else {
        assert!(!d.devices.is_empty(), "expected whole disks {disks:?}, got {:?}", d.devices);
        for dev in &d.devices {
            assert!(disks.contains(&dev.name), "device {} is not a whole disk", dev.name);
            assert!((0.0..=100.0).contains(&dev.util_pct));
        }
        // sorted busiest first
        let utils: Vec<f64> = d.devices.iter().map(|x| x.util_pct).collect();
        assert!(utils.windows(2).all(|w| w[0] >= w[1]));
    }
    assert_eq!(d.available, d.method != "none");
}

/// Force the fallback chain even on kernels with PSI, like
/// `symo_force_cli` for packages.yml: `symo_force_fallback` is a test-only
/// switch that bypasses sanitize_params on purpose.
#[tokio::test]
async fn io_pressure_playbook_fallback_chain() {
    if !ansible_available() {
        return;
    }
    let o = runner().run("io_pressure.yml", &Target::local(), &json!({"symo_force_fallback": true})).await.unwrap();
    assert!(o.success, "{:?}\n{}", o.error, o.output);
    let d: IoPressureData =
        serde_json::from_value(TaskKind::IoPressure.normalize_output(o.result.unwrap()).unwrap()).unwrap();
    assert!(d.some.is_none() && d.full.is_none(), "no PSI data in fallback mode: {d:?}");
    assert_io_fallback(&d);
}

#[tokio::test]
async fn disk_playbook() {
    if !ansible_available() {
        return;
    }
    let d: DiskData = run_typed(TaskKind::Disk, json!({})).await;
    assert!(!d.filesystems.is_empty());
    let root = d.filesystems.iter().find(|f| f.mount == "/").expect("root filesystem present");
    assert!(root.size_kb > 0);
    assert!((0.0..=100.0).contains(&root.used_percent));
    assert!(d.filesystems.iter().all(|f| f.fstype != "tmpfs"));
}

#[tokio::test]
async fn network_playbook_reachable() {
    if !ansible_available() {
        return;
    }
    let d: NetworkData = run_typed(TaskKind::Network, json!({"target_host": "127.0.0.1", "ping_count": 2})).await;
    assert_eq!(d.target, "127.0.0.1");
    assert!(d.reachable, "{d:?}");
    assert_eq!(d.transmitted, 2);
    assert_eq!(d.received, 2);
    assert_eq!(d.packet_loss_percent, 0.0);
    assert!(d.rtt_avg_ms.is_some());
    assert_eq!(d.port, None);
}

#[tokio::test]
async fn network_playbook_unreachable_and_closed_port() {
    if !ansible_available() {
        return;
    }
    // TEST-NET-1 (RFC 5737) is never routed; port 9 on it is closed/unreachable.
    let d: NetworkData =
        run_typed(TaskKind::Network, json!({"target_host": "192.0.2.1", "ping_count": 1, "check_port": 9})).await;
    assert!(!d.reachable, "{d:?}");
    assert_eq!(d.received, 0);
    assert_eq!(d.packet_loss_percent, 100.0);
    assert_eq!(d.port, Some(9));
    assert_eq!(d.port_open, Some(false));
}

#[tokio::test]
async fn os_info_playbook() {
    if !ansible_available() {
        return;
    }
    let d: OsInfoData = run_typed(TaskKind::OsInfo, json!({})).await;
    assert!(!d.distribution.is_empty() && d.distribution != "unknown");
    let uname = Command::new("uname").arg("-r").output().unwrap();
    assert_eq!(d.kernel, String::from_utf8_lossy(&uname.stdout).trim());
    assert!(d.uptime_seconds > 0);
    assert!(!d.architecture.is_empty());
}

#[tokio::test]
async fn packages_playbook() {
    if !ansible_available() {
        return;
    }
    let d: PackagesData = run_typed(TaskKind::Packages, json!({})).await;
    assert!(d.count > 10, "expected installed packages, got {}", d.count);
    assert_eq!(d.count, d.packages.len());
    assert!(d.packages.iter().all(|p| !p.name.is_empty() && !p.version.is_empty()));
    // every Linux distribution has some flavour of bash or coreutils installed
    assert!(d.packages.iter().any(|p| p.name == "bash" || p.name.starts_with("coreutils")));
}

#[tokio::test]
async fn packages_playbook_cli_fallback_matches_package_facts() {
    if !ansible_available() {
        return;
    }
    // Hosts without python3-apt / rpm bindings use dpkg-query / rpm instead.
    // Bypasses sanitize_params on purpose: `symo_force_cli` is a test-only switch.
    let o = runner().run("packages.yml", &Target::local(), &json!({"symo_force_cli": true})).await.unwrap();
    assert!(o.success, "{:?}\n{}", o.error, o.output);
    let cli: PackagesData =
        serde_json::from_value(TaskKind::Packages.normalize_output(o.result.unwrap()).unwrap()).unwrap();
    let facts: PackagesData = run_typed(TaskKind::Packages, json!({})).await;
    assert!(cli.count > 10);
    assert!(cli.packages.iter().all(|p| !p.name.is_empty() && !p.version.is_empty() && !p.version.contains('\t')));
    // both methods must see (nearly) the same package set
    let diff = (cli.count as i64 - facts.count as i64).abs();
    assert!(diff <= 5, "cli {} vs package_facts {}", cli.count, facts.count);
    let bash_cli = cli.packages.iter().find(|p| p.name == "bash");
    let bash_facts = facts.packages.iter().find(|p| p.name == "bash");
    assert_eq!(bash_cli, bash_facts);
}

#[tokio::test]
async fn updates_playbook() {
    if !ansible_available() {
        return;
    }
    let d: UpdatesData = run_typed(TaskKind::Updates, json!({})).await;
    assert!(["apt", "dnf", "dnf5", "yum", "zypper"].contains(&d.pkg_mgr.as_str()), "{}", d.pkg_mgr);
    for u in &d.upgradable {
        assert!(!u.name.is_empty() && !u.version.is_empty(), "{u:?}");
        assert!(!u.name.contains(' '));
    }
    assert!(d.removable.iter().all(|n| !n.is_empty() && !n.contains(' ')));
}

#[tokio::test]
async fn logs_playbook_transfers_and_flags_missing_files() {
    if !ansible_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let small = dir.path().join("app.log");
    std::fs::write(&small, "started\nERROR: db connection lost\nwarning: retrying\nok\n").unwrap();
    let big = dir.path().join("big.log");
    std::fs::write(&big, format!("{}\nTAIL error marker\n", "x".repeat(5000))).unwrap();

    let params = json!({
        "paths": [small, big, "/nonexistent/symo.log"],
        "max_bytes": 1024,
        "journal": false,
    });
    let (outcome, v) = run_kind(TaskKind::Logs, params).await;
    let d: LogsPlaybookOutput = serde_json::from_value(v).unwrap();
    assert_eq!(d.files.len(), 3, "journal disabled => only the requested files");

    let f0 = &d.files[0];
    assert!(f0.exists && !f0.truncated && f0.error.is_none());
    let content = std::fs::read_to_string(outcome.output_dir().join(f0.local_file.as_ref().unwrap())).unwrap();
    assert!(content.contains("ERROR: db connection lost"));
    let a = symoai::logs::analyze(&content);
    assert_eq!((a.error_count, a.warning_count), (1, 1));

    let f1 = &d.files[1];
    assert!(f1.truncated, "file larger than max_bytes must be truncated");
    let tail = std::fs::read(outcome.output_dir().join(f1.local_file.as_ref().unwrap())).unwrap();
    assert_eq!(tail.len(), 1024);
    assert!(String::from_utf8_lossy(&tail).ends_with("TAIL error marker\n"));

    let f2 = &d.files[2];
    assert!(!f2.exists);
    assert!(f2.local_file.is_none());
    assert_eq!(f2.error.as_deref(), Some("not found"));
}

#[tokio::test]
async fn logs_playbook_with_journal() {
    if !ansible_available() {
        return;
    }
    let (_, v) = run_kind(TaskKind::Logs, json!({"paths": [], "journal": true, "journal_lines": 50})).await;
    let d: LogsPlaybookOutput = serde_json::from_value(v).unwrap();
    assert_eq!(d.files.len(), 1);
    assert_eq!(d.files[0].path, "journalctl");
}

#[tokio::test]
async fn failing_playbook_reports_error() {
    if !ansible_available() {
        return;
    }
    // unreachable SSH target: nothing listens on port 1
    let target = Target {
        host: "127.0.0.1".into(),
        port: 1,
        user: "nobody".into(),
        password: None,
        private_key: None,
        use_become: false,
        become_password: None,
        connection: None,
    };
    let o = runner().run("cpu.yml", &target, &json!({})).await.unwrap();
    assert!(!o.success);
    assert!(o.unreachable, "{}", o.output);
    assert!(o.error.unwrap().starts_with("unreachable:"));
}

#[tokio::test]
async fn upgrade_playbook_refuses_without_privileges() {
    if !ansible_available() {
        return;
    }
    // Safety: never run the server update for real on the machine running the tests.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("running as root – skipping (would really update this machine)");
        return;
    }
    let params = TaskKind::Upgrade.sanitize_params(&Value::Null).unwrap();
    let o = runner().run(&TaskKind::Upgrade.playbook(), &Target::local(), &params).await.unwrap();
    assert!(!o.success);
    assert!(o.error.as_deref().unwrap_or("").contains("needs root privileges"), "{:?}", o.error);
    // it stopped before listing or changing anything
    assert!(!o.output.contains("List upgradable"), "{}", o.output);
}

/// Real server update against a disposable SSH server. Set
/// SYMO_TEST_TARGET=host:port:user:password (sudo password = password), e.g.
/// the container from `make target` (127.0.0.1:2222:symo:symo).
#[tokio::test]
async fn upgrade_playbook_on_test_target() {
    let Ok(spec) = std::env::var("SYMO_TEST_TARGET") else {
        eprintln!("SYMO_TEST_TARGET not set – skipping real upgrade test");
        return;
    };
    if !ansible_available() {
        return;
    }
    let parts: Vec<&str> = spec.splitn(4, ':').collect();
    assert_eq!(parts.len(), 4, "SYMO_TEST_TARGET=host:port:user:password");
    let target = Target {
        host: parts[0].into(),
        port: parts[1].parse().unwrap(),
        user: parts[2].into(),
        password: Some(parts[3].into()),
        private_key: None,
        use_become: true,
        become_password: Some(parts[3].into()),
        connection: None,
    };
    let params = TaskKind::Upgrade.sanitize_params(&json!({"autoremove": true})).unwrap();
    let r = runner();
    let o = r.run_with_timeout("upgrade.yml", &target, &params, Duration::from_secs(1800)).await.unwrap();
    assert!(o.success, "{:?}\n{}", o.error, o.output);
    let d: UpgradeData =
        serde_json::from_value(TaskKind::Upgrade.normalize_output(o.result.unwrap()).unwrap()).unwrap();
    eprintln!("upgraded {} package(s), reboot required: {}", d.upgraded.len(), d.reboot_required);
    assert_eq!(d.remaining, 0, "all updates installed");
    assert!(!d.rebooted, "reboot_if_required is off");
    assert!(!d.boot_id.is_empty());

    // a second run has nothing left to do
    let o = r.run_with_timeout("upgrade.yml", &target, &params, Duration::from_secs(1800)).await.unwrap();
    assert!(o.success, "{:?}", o.error);
    let d2: UpgradeData = serde_json::from_value(o.result.unwrap()).unwrap();
    assert!(d2.upgraded.is_empty());
    assert_eq!(d2.boot_id, d.boot_id);
}

#[tokio::test]
async fn reboot_playbook_refuses_without_privileges() {
    if !ansible_available() {
        return;
    }
    // Safety: never reboot the machine running the tests.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("running as root – skipping (would really reboot this machine)");
        return;
    }
    let params = TaskKind::Reboot.sanitize_params(&Value::Null).unwrap();
    let o = runner().run(&TaskKind::Reboot.playbook(), &Target::local(), &params).await.unwrap();
    assert!(!o.success);
    assert!(o.error.as_deref().unwrap_or("").contains("needs root privileges"), "{:?}", o.error);
    assert!(!o.output.contains("Reboot and wait"), "stopped before rebooting: {}", o.output);
}

/// "Only if required" against a disposable SSH server (SYMO_TEST_TARGET, see
/// upgrade_playbook_on_test_target): containers never require a reboot, so
/// the playbook must succeed without rebooting.
#[tokio::test]
async fn reboot_playbook_only_if_required_on_test_target() {
    let Ok(spec) = std::env::var("SYMO_TEST_TARGET") else {
        eprintln!("SYMO_TEST_TARGET not set – skipping");
        return;
    };
    if !ansible_available() {
        return;
    }
    let parts: Vec<&str> = spec.splitn(4, ':').collect();
    let target = Target {
        host: parts[0].into(),
        port: parts[1].parse().unwrap(),
        user: parts[2].into(),
        password: Some(parts[3].into()),
        private_key: None,
        use_become: true,
        become_password: Some(parts[3].into()),
        connection: None,
    };
    let params = TaskKind::Reboot.sanitize_params(&json!({"only_if_required": true})).unwrap();
    let o = runner().run("reboot.yml", &target, &params).await.unwrap();
    assert!(o.success, "{:?}\n{}", o.error, o.output);
    let d: RebootData = serde_json::from_value(TaskKind::Reboot.normalize_output(o.result.unwrap()).unwrap()).unwrap();
    assert!(!d.reboot_required && !d.rebooted, "{d:?}");
    assert_eq!(d.boot_id_before, d.boot_id_after);
    assert!(!d.boot_id_before.is_empty());
}

#[tokio::test]
async fn autoremove_playbook_refuses_without_privileges() {
    if !ansible_available() {
        return;
    }
    // Safety: never remove packages on the machine running the tests.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("running as root – skipping (would really remove packages here)");
        return;
    }
    let params = TaskKind::Autoremove.sanitize_params(&Value::Null).unwrap();
    let o = runner().run(&TaskKind::Autoremove.playbook(), &Target::local(), &params).await.unwrap();
    assert!(!o.success);
    assert!(o.error.as_deref().unwrap_or("").contains("needs root privileges"), "{:?}", o.error);
    assert!(!o.output.contains("Remove unneeded packages (apt)"), "stopped before removing: {}", o.output);
}

/// Real removal against a disposable SSH server (SYMO_TEST_TARGET, see
/// upgrade_playbook_on_test_target). SYMO_TEST_EXPECT_REMOVED=pkg[,pkg]
/// additionally checks that these packages were removed (e.g. prepare with
/// `apt-get install -y cowsay && apt-mark auto cowsay` on the target).
#[tokio::test]
async fn autoremove_playbook_on_test_target() {
    let Ok(spec) = std::env::var("SYMO_TEST_TARGET") else {
        eprintln!("SYMO_TEST_TARGET not set – skipping");
        return;
    };
    if !ansible_available() {
        return;
    }
    let parts: Vec<&str> = spec.splitn(4, ':').collect();
    let target = Target {
        host: parts[0].into(),
        port: parts[1].parse().unwrap(),
        user: parts[2].into(),
        password: Some(parts[3].into()),
        private_key: None,
        use_become: true,
        become_password: Some(parts[3].into()),
        connection: None,
    };
    let params = TaskKind::Autoremove.sanitize_params(&Value::Null).unwrap();
    let r = runner();
    let o = r.run("autoremove.yml", &target, &params).await.unwrap();
    assert!(o.success, "{:?}\n{}", o.error, o.output);
    let d: AutoremoveData =
        serde_json::from_value(TaskKind::Autoremove.normalize_output(o.result.unwrap()).unwrap()).unwrap();
    eprintln!("removed: {:?}", d.removed);
    assert_eq!(d.remaining, 0, "nothing unneeded left");
    if let Ok(expected) = std::env::var("SYMO_TEST_EXPECT_REMOVED") {
        for p in expected.split(',').filter(|p| !p.is_empty()) {
            assert!(d.removed.iter().any(|r| r == p), "{p} not removed: {:?}", d.removed);
        }
    }
    // a second run has nothing to do
    let o = r.run("autoremove.yml", &target, &params).await.unwrap();
    assert!(o.success, "{:?}", o.error);
    let d2: AutoremoveData = serde_json::from_value(o.result.unwrap()).unwrap();
    assert!(d2.removed.is_empty(), "{:?}", d2.removed);
}

#[tokio::test]
async fn disk_io_playbook() {
    if !ansible_available() {
        return;
    }
    let d: DiskIoData = run_typed(TaskKind::DiskIo, json!({"sample_seconds": 1})).await;
    assert!((0.9..5.0).contains(&d.interval_seconds), "sample interval {}", d.interval_seconds);
    assert!(!d.devices.is_empty(), "at least one physical disk");
    for dev in &d.devices {
        assert!(!dev.name.starts_with("loop") && !dev.name.starts_with("zram") && !dev.name.starts_with("dm-") && !dev.name.starts_with("sr"), "{}", dev.name);
        assert!(!dev.name.chars().last().unwrap().is_ascii_digit() || dev.name.starts_with("nvme") || dev.name.starts_with("mmcblk"),
            "partition reported: {}", dev.name);
        assert!((0.0..=100.0).contains(&dev.utilization_percent));
        assert!(dev.read_bytes_per_sec >= 0.0 && dev.write_bytes_per_sec >= 0.0 && dev.read_iops >= 0.0 && dev.write_iops >= 0.0);
    }
}

#[tokio::test]
async fn net_io_playbook() {
    if !ansible_available() {
        return;
    }
    let d: NetIoData = run_typed(TaskKind::NetIo, json!({"sample_seconds": 1})).await;
    assert!((0.9..5.0).contains(&d.interval_seconds), "sample interval {}", d.interval_seconds);
    assert!(!d.interfaces.is_empty(), "at least one interface besides lo");
    for i in &d.interfaces {
        assert!(i.name != "lo" && !i.name.starts_with("veth"), "{}", i.name);
        assert!(i.rx_bytes_per_sec >= 0.0 && i.tx_bytes_per_sec >= 0.0);
        if let Some(u) = i.utilization_percent {
            assert!(i.speed_mbps.is_some() && u >= 0.0);
        }
    }
}

#[tokio::test]
async fn containers_playbook() {
    if !ansible_available() {
        return;
    }
    let d: ContainersData = run_typed(TaskKind::Containers, json!({})).await;
    let names: Vec<&str> = d.engines.iter().map(|e| e.engine.as_str()).collect();
    assert_eq!(names, vec!["docker", "podman"]);
    for e in &d.engines {
        let installed = Command::new("sh").arg("-c").arg(format!("command -v {}", e.engine)).output().unwrap().status.success();
        assert_eq!(e.available, installed, "{}", e.engine);
        for c in &e.containers {
            assert!(!c.name.is_empty() && !c.state.is_empty(), "{c:?}");
            if c.state != "running" {
                assert!(c.cpu_percent.is_none());
            }
        }
    }
}

#[tokio::test]
async fn libvirt_playbook_without_virsh() {
    if !ansible_available() {
        return;
    }
    let d: LibvirtData = run_typed(TaskKind::Libvirt, json!({})).await;
    let installed = Command::new("sh").arg("-c").arg("command -v virsh").output().unwrap().status.success();
    assert_eq!(d.available, installed);
    assert_eq!(d.uri, "qemu:///system");
    if !installed {
        assert!(d.domains.is_empty() && d.error.is_none());
    }
}

/// libvirt's mock driver (test:///default) on the disposable SSH server
/// (SYMO_TEST_TARGET); needs `virsh` there (apt-get install libvirt-clients).
#[tokio::test]
async fn libvirt_playbook_test_driver_on_test_target() {
    let Ok(spec) = std::env::var("SYMO_TEST_TARGET") else {
        eprintln!("SYMO_TEST_TARGET not set – skipping");
        return;
    };
    if !ansible_available() {
        return;
    }
    let parts: Vec<&str> = spec.splitn(4, ':').collect();
    let target = Target {
        host: parts[0].into(),
        port: parts[1].parse().unwrap(),
        user: parts[2].into(),
        password: Some(parts[3].into()),
        private_key: None,
        use_become: false,
        become_password: None,
        connection: None,
    };
    let params = TaskKind::Libvirt.sanitize_params(&json!({"libvirt_uri": "test:///default"})).unwrap();
    let o = runner().run("libvirt.yml", &target, &params).await.unwrap();
    assert!(o.success, "{:?}\n{}", o.error, o.output);
    let d: LibvirtData = serde_json::from_value(TaskKind::Libvirt.normalize_output(o.result.unwrap()).unwrap()).unwrap();
    if !d.available {
        eprintln!("virsh not installed on the test target – skipping");
        return;
    }
    assert!(d.error.is_none(), "{:?}", d.error);
    let vm = d.domains.iter().find(|x| x.name == "test").expect("mock VM 'test'");
    assert_eq!(vm.state, "running");
    assert!(vm.vcpus.unwrap_or(0) >= 1 && vm.max_memory_kb.unwrap_or(0) > 0);
    assert!(d.pools.iter().any(|p| p.state == "running" && p.capacity_bytes.unwrap_or(0) > 0));
    assert!(d.networks.iter().any(|n| n.name == "default" && n.active));
}
