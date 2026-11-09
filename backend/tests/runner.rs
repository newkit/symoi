//! Process handling of the ansible runner: on timeout the whole process tree
//! of ansible-playbook (ssh, sshpass, …) must be terminated, nothing may be
//! left behind.

use serde_json::json;
use std::{os::unix::fs::PermissionsExt, path::PathBuf, time::Duration};
use symoi::ansible::{Runner, Target};

/// kill_all_running() affects every run in this process, so the tests must not overlap.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn alive(pid: i32) -> bool {
    // a reaped or zombie process counts as gone
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !stat.rsplit(')').next().unwrap_or("").trim_start().starts_with('Z'),
        Err(_) => false,
    }
}

#[tokio::test]
async fn timeout_kills_whole_process_group() {
    let _serial = SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("child.pid");
    // Fake ansible-playbook: starts a long-running child (like ssh) and waits.
    let fake = dir.path().join("fake-ansible-playbook");
    std::fs::write(&fake, format!("#!/bin/sh\nsleep 300 &\necho $! > {}\nwait\n", pidfile.display())).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let runner = Runner {
        bin: fake.to_string_lossy().into_owned(),
        playbook_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ansible/playbooks"),
        timeout: Duration::from_secs(2),
        host_key_checking: false,
        custom_playbooks: true,
    };
    let outcome = runner.run("cpu.yml", &Target::local(), &json!({})).await.unwrap();
    assert!(!outcome.success);
    assert_eq!(outcome.error.as_deref(), Some("timed out after 2s"));

    let child: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
    // SIGTERM is sent immediately, SIGKILL after a grace period
    for _ in 0..50 {
        if !alive(child) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("child process {child} of ansible-playbook survived the timeout");
}

#[tokio::test]
async fn kill_all_running_stops_active_runs() {
    let _serial = SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("child.pid");
    let fake = dir.path().join("fake-ansible-playbook");
    std::fs::write(&fake, format!("#!/bin/sh\nsleep 300 &\necho $! > {}\nwait\n", pidfile.display())).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let runner = Runner {
        bin: fake.to_string_lossy().into_owned(),
        playbook_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ansible/playbooks"),
        timeout: Duration::from_secs(120),
        host_key_checking: false,
        custom_playbooks: true,
    };
    let run = tokio::spawn(async move { runner.run("cpu.yml", &Target::local(), &json!({})).await.unwrap() });
    // wait until the fake has started its child
    for _ in 0..50 {
        if pidfile.exists() && !std::fs::read_to_string(&pidfile).unwrap().trim().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let child: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();

    // what the backend does on SIGTERM / Ctrl-C
    assert!(symoi::ansible::kill_all_running().await >= 1);
    let outcome = tokio::time::timeout(Duration::from_secs(10), run).await.expect("run finished").unwrap();
    assert!(!outcome.success);
    for _ in 0..50 {
        if !alive(child) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("child process {child} survived kill_all_running");
}
