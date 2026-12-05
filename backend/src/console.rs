//! Browser console (SPECIFICATION § 12.3): `ssh` or `mosh` to a server in a
//! pseudo terminal, bridged to a WebSocket by `api/console.rs`.
//!
//! Credentials come from the server's inventory data: the SSH key is
//! written to a private temporary directory for the session; a password is
//! handed to `sshpass -e` through the environment, never on the command
//! line. Host key checking follows the `host_key_checking` setting.

use crate::ansible::Target;
use std::{
    io::{Read, Write},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use tokio::sync::mpsc;

/// Sessions without input for this long are closed.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Concurrent console sessions (all users).
pub const MAX_SESSIONS: usize = 32;

static SESSIONS: AtomicUsize = AtomicUsize::new(0);

/// Counts a running session; released on drop.
pub struct SessionSlot(());

impl SessionSlot {
    pub fn acquire() -> Option<Self> {
        let mut cur = SESSIONS.load(Ordering::SeqCst);
        loop {
            if cur >= MAX_SESSIONS {
                return None;
            }
            match SESSIONS.compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return Some(Self(())),
                Err(v) => cur = v,
            }
        }
    }
}

impl Drop for SessionSlot {
    fn drop(&mut self) {
        SESSIONS.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Ssh,
    Mosh,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "ssh" => Some(Self::Ssh),
            "mosh" => Some(Self::Mosh),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ssh => "ssh",
            Self::Mosh => "mosh",
        }
    }
}

/// The program to start in the pty.
#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleCommand {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Host name / user as they may appear on an ssh command line.
fn safe_token(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('-') && s.len() <= 253 && s.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:[]%@".contains(c))
}

/// Builds the `ssh` / `mosh` command for a server. `key_file`: the private
/// key written for this session (key authentication).
pub fn build_command(t: &Target, mode: Mode, root: bool, key_file: Option<&Path>, host_key_checking: bool) -> Result<ConsoleCommand, String> {
    if !safe_token(&t.host) || !safe_token(&t.user) || t.user.contains('@') {
        return Err("invalid host or user name".into());
    }
    let mut ssh: Vec<String> = vec!["ssh".into()];
    if mode == Mode::Ssh {
        ssh.push("-tt".into());
    }
    let opt = |o: &str| ["-o".to_string(), o.to_string()];
    ssh.extend(["-p".into(), t.port.to_string()]);
    ssh.extend(opt("ConnectTimeout=15"));
    ssh.extend(opt("ServerAliveInterval=30"));
    if host_key_checking {
        ssh.extend(opt("StrictHostKeyChecking=yes"));
    } else {
        ssh.extend(opt("StrictHostKeyChecking=no"));
        ssh.extend(opt("UserKnownHostsFile=/dev/null"));
        ssh.extend(opt("LogLevel=ERROR"));
    }
    let mut env = vec![("TERM".to_string(), "xterm-256color".to_string()), ("LANG".to_string(), "C.UTF-8".to_string())];
    let mut prefix: Vec<String> = Vec::new();
    match (key_file, t.password.as_deref().filter(|p| !p.is_empty())) {
        (Some(k), _) => {
            ssh.extend(["-i".into(), k.display().to_string()]);
            ssh.extend(opt("IdentitiesOnly=yes"));
            ssh.extend(opt("BatchMode=yes"));
        }
        (None, Some(pw)) => {
            prefix = vec!["sshpass".into(), "-e".into()];
            env.push(("SSHPASS".into(), pw.to_string()));
            ssh.extend(opt("PreferredAuthentications=password,keyboard-interactive"));
            ssh.extend(opt("PubkeyAuthentication=no"));
        }
        (None, None) => {}
    }
    ssh.extend(["-l".into(), t.user.clone()]);
    let remote: Vec<String> = if root { vec!["sudo".into(), "-i".into()] } else { vec![] };
    let full: Vec<String> = match mode {
        Mode::Ssh => {
            let mut v = prefix;
            v.extend(ssh);
            v.push("--".into());
            v.push(t.host.clone());
            v.extend(remote);
            v
        }
        Mode::Mosh => {
            // mosh splits --ssh like a shell: every part is a safe token here
            let mut ssh_cmd = prefix;
            ssh_cmd.extend(ssh);
            let mut v = vec!["mosh".to_string(), format!("--ssh={}", ssh_cmd.join(" ")), "--".into(), t.host.clone()];
            v.extend(remote);
            v
        }
    };
    let mut it = full.into_iter();
    let program = it.next().expect("program");
    Ok(ConsoleCommand { program, args: it.collect(), env })
}

/// Whether `mosh` is installed on the Symoi host.
pub fn mosh_installed() -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("mosh").is_file()))
}

/// Private directory with the session's key file (deleted on drop).
pub struct KeyDir {
    _dir: tempfile::TempDir,
    pub path: PathBuf,
}

pub fn write_key(private_key: &str) -> std::io::Result<KeyDir> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::Builder::new().prefix("symoi-console-").tempdir()?;
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
    let path = dir.path().join("key");
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let mut key = private_key.to_string();
    if !key.ends_with('\n') {
        key.push('\n');
    }
    f.write_all(key.as_bytes())?;
    Ok(KeyDir { _dir: dir, path })
}

/// Client → server control messages (text frames); input is sent as binary.
#[derive(Debug, PartialEq, serde::Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Control {
    Resize { cols: u16, rows: u16 },
    Input { data: String },
}

pub fn parse_control(s: &str) -> Option<Control> {
    let c: Control = serde_json::from_str(s).ok()?;
    match c {
        Control::Resize { cols, rows } if (1..=1000).contains(&cols) && (1..=1000).contains(&rows) => Some(c),
        Control::Resize { .. } => None,
        c => Some(c),
    }
}

/// Origin check against cross-site WebSocket hijacking: when the browser
/// sends an Origin, its host must be the host the request was sent to.
pub fn origin_allowed(origin: Option<&str>, host: Option<&str>, forwarded_host: Option<&str>) -> bool {
    let Some(origin) = origin else { return true };
    let Some(o) = origin.split_once("://").map(|(_, rest)| rest.trim_end_matches('/')) else { return false };
    [host, forwarded_host].into_iter().flatten().any(|h| h.split(',').next().is_some_and(|h| h.trim().eq_ignore_ascii_case(o)))
}

/// A process in a pseudo terminal.
pub struct PtyProcess {
    pub child: tokio::process::Child,
    master: OwnedFd,
}

fn winsize(cols: u16, rows: u16) -> libc::winsize {
    libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 }
}

impl PtyProcess {
    pub fn spawn(cmd: &ConsoleCommand, cols: u16, rows: u16) -> std::io::Result<Self> {
        let (mut master, mut slave) = (0, 0);
        let ws = winsize(cols, rows);
        // SAFETY: openpty writes two file descriptors; termios = default
        if unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &ws) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: both descriptors were just created and are owned here
        let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        // the master must not leak into the child
        // SAFETY: fcntl on an owned descriptor
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        let mut c = tokio::process::Command::new(&cmd.program);
        c.args(&cmd.args)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into()))
            .env("HOME", std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave))
            .kill_on_drop(true);
        for (k, v) in &cmd.env {
            c.env(k, v);
        }
        // SAFETY: only async-signal-safe calls between fork and exec
        unsafe {
            c.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = c.spawn()?;
        Ok(Self { child, master })
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let ws = winsize(cols, rows);
        // SAFETY: TIOCSWINSZ on the owned master descriptor
        unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ as _, &ws) };
    }

    /// Output of the terminal (until the process ends) and a sender for
    /// input; both run on blocking threads.
    pub fn io(&self) -> std::io::Result<(mpsc::Receiver<Vec<u8>>, mpsc::Sender<Vec<u8>>)> {
        let (out_tx, out_rx) = mpsc::channel::<Vec<u8>>(64);
        let (in_tx, mut in_rx) = mpsc::channel::<Vec<u8>>(64);
        let mut reader = std::fs::File::from(self.master.try_clone()?);
        let mut writer = std::fs::File::from(self.master.try_clone()?);
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    // EIO once the last process holding the terminal exits
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if out_tx.blocking_send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        std::thread::spawn(move || {
            while let Some(data) = in_rx.blocking_recv() {
                if writer.write_all(&data).is_err() {
                    break;
                }
            }
        });
        Ok((out_rx, in_tx))
    }

    /// Ends the session: SIGHUP to the process group, SIGKILL after 2 s.
    pub async fn terminate(&mut self) {
        if let Some(pid) = self.child.id() {
            // SAFETY: signal to the session's own process group
            unsafe { libc::kill(-(pid as i32), libc::SIGHUP) };
            if tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await.is_err() {
                // SAFETY: as above
                unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
                let _ = self.child.wait().await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(password: Option<&str>) -> Target {
        Target {
            host: "web01.example".into(),
            port: 2222,
            user: "admin".into(),
            password: password.map(Into::into),
            private_key: None,
            use_become: false,
            become_password: None,
            connection: None,
            snmp: None,
        }
    }

    #[test]
    fn ssh_with_a_key() {
        let c = build_command(&target(None), Mode::Ssh, false, Some(Path::new("/tmp/k/key")), false).unwrap();
        assert_eq!(c.program, "ssh");
        let a = c.args.join(" ");
        assert!(a.starts_with("-tt -p 2222 "), "{a}");
        assert!(a.contains("-i /tmp/k/key -o IdentitiesOnly=yes -o BatchMode=yes"));
        assert!(a.contains("-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null"));
        assert!(a.ends_with("-l admin -- web01.example"), "{a}");
        assert!(!c.env.iter().any(|(k, _)| k == "SSHPASS"));
    }

    #[test]
    fn password_goes_through_the_environment() {
        let c = build_command(&target(Some("s3cret pw")), Mode::Ssh, true, None, true).unwrap();
        assert_eq!(c.program, "sshpass");
        assert_eq!(&c.args[..2], ["-e", "ssh"]);
        assert!(!c.args.iter().any(|a| a.contains("s3cret")), "never on the command line: {:?}", c.args);
        assert!(c.env.contains(&("SSHPASS".into(), "s3cret pw".into())));
        let a = c.args.join(" ");
        assert!(a.contains("-o StrictHostKeyChecking=yes") && !a.contains("UserKnownHostsFile"), "host key checking on: {a}");
        assert!(a.ends_with("-- web01.example sudo -i"), "root shell: {a}");
        assert!(c.env.contains(&("TERM".into(), "xterm-256color".into())));
    }

    #[test]
    fn mosh_wraps_ssh() {
        let c = build_command(&target(Some("pw")), Mode::Mosh, false, None, false).unwrap();
        assert_eq!(c.program, "mosh");
        assert!(c.args[0].starts_with("--ssh=sshpass -e ssh -p 2222 "), "{:?}", c.args);
        assert!(!c.args[0].contains("-tt"));
        assert_eq!(&c.args[1..], ["--", "web01.example"]);
        assert!(c.env.contains(&("LANG".into(), "C.UTF-8".into())), "mosh needs UTF-8");
    }

    #[test]
    fn rejects_option_injection() {
        let mut t = target(None);
        t.host = "-oProxyCommand=touch /tmp/x".into();
        assert!(build_command(&t, Mode::Ssh, false, None, false).is_err());
        let mut t = target(None);
        t.user = "root -oProxyCommand=x".into();
        assert!(build_command(&t, Mode::Ssh, false, None, false).is_err());
        let mut t = target(None);
        t.host = "a b".into();
        assert!(build_command(&t, Mode::Mosh, false, None, false).is_err());
        let mut t = target(None);
        t.host = "2001:db8::1".into();
        assert!(build_command(&t, Mode::Ssh, false, None, false).is_ok(), "IPv6");
    }

    #[test]
    fn control_messages() {
        assert_eq!(parse_control(r#"{"type":"resize","cols":120,"rows":40}"#), Some(Control::Resize { cols: 120, rows: 40 }));
        assert_eq!(parse_control(r#"{"type":"input","data":"ls\r"}"#), Some(Control::Input { data: "ls\r".into() }));
        assert_eq!(parse_control(r#"{"type":"resize","cols":0,"rows":40}"#), None);
        assert_eq!(parse_control(r#"{"type":"exec","cmd":"rm"}"#), None);
        assert_eq!(parse_control("not json"), None);
    }

    #[test]
    fn origin_check() {
        assert!(origin_allowed(None, Some("symoi.lan"), None), "non-browser clients send no Origin");
        assert!(origin_allowed(Some("http://localhost:5173"), Some("localhost:5173"), None));
        assert!(origin_allowed(Some("https://symoi.example.org"), Some("127.0.0.1:8080"), Some("symoi.example.org")), "behind a proxy");
        assert!(!origin_allowed(Some("https://evil.example"), Some("symoi.lan"), None));
        assert!(!origin_allowed(Some("null"), Some("symoi.lan"), None));
        assert!(!origin_allowed(Some("https://symoi.lan.evil.example"), Some("symoi.lan"), None));
    }

    #[test]
    fn session_slots_are_limited() {
        let slots: Vec<_> = (0..MAX_SESSIONS).map_while(|_| SessionSlot::acquire()).collect();
        assert!(SessionSlot::acquire().is_none() || slots.len() < MAX_SESSIONS, "limit reached");
        drop(slots);
        assert!(SessionSlot::acquire().is_some(), "released on drop");
    }

    #[test]
    fn key_file_is_private_and_removed() {
        use std::os::unix::fs::PermissionsExt;
        let k = write_key("-----BEGIN KEY-----\nabc\n-----END KEY-----").unwrap();
        let mode = std::fs::metadata(&k.path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(std::fs::read_to_string(&k.path).unwrap().ends_with("-----END KEY-----\n"));
        let p = k.path.clone();
        drop(k);
        assert!(!p.exists());
    }

    async fn read_until(seen: &mut String, out: &mut mpsc::Receiver<Vec<u8>>, needle: &str) -> Result<(), tokio::time::error::Elapsed> {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !seen.contains(needle) {
                match out.recv().await {
                    Some(b) => seen.push_str(&String::from_utf8_lossy(&b)),
                    None => break,
                }
            }
        })
        .await
    }

    #[tokio::test]
    async fn pty_runs_an_interactive_program() {
        let cmd = ConsoleCommand {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "stty size; read x; echo got-$x; exit 3".into()],
            env: vec![("TERM".into(), "xterm".into())],
        };
        let mut p = PtyProcess::spawn(&cmd, 100, 30).unwrap();
        let (mut out, input) = p.io().unwrap();
        let mut seen = String::new();
        read_until(&mut seen, &mut out, "30 100").await.expect("terminal size");
        input.send(b"hello\r".to_vec()).await.unwrap();
        read_until(&mut seen, &mut out, "got-hello").await.expect("echo of the input");
        let status = tokio::time::timeout(Duration::from_secs(10), p.child.wait()).await.unwrap().unwrap();
        assert_eq!(status.code(), Some(3));
    }

    #[tokio::test]
    async fn terminate_ends_the_process_group() {
        let cmd = ConsoleCommand { program: "/bin/sh".into(), args: vec!["-c".into(), "sleep 60 & sleep 60".into()], env: vec![] };
        let mut p = PtyProcess::spawn(&cmd, 80, 24).unwrap();
        p.resize(120, 40);
        tokio::time::timeout(Duration::from_secs(5), p.terminate()).await.expect("terminated");
        assert!(p.child.try_wait().unwrap().is_some());
    }

    /// Against the disposable SSH container (SYMO_TEST_TARGET=host:port:user:password).
    #[tokio::test]
    async fn ssh_session_against_the_test_target() {
        let Ok(spec) = std::env::var("SYMO_TEST_TARGET") else { return };
        let p: Vec<&str> = spec.splitn(4, ':').collect();
        let t = Target { host: p[0].into(), port: p[1].parse().unwrap(), user: p[2].into(), password: Some(p[3].into()), ..target(None) };
        let cmd = build_command(&t, Mode::Ssh, false, None, false).unwrap();
        let mut proc_ = PtyProcess::spawn(&cmd, 80, 24).unwrap();
        let (mut out, input) = proc_.io().unwrap();
        input.send(b"echo symoi-$((6*7)); exit\r".to_vec()).await.unwrap();
        let mut seen = String::new();
        let ok = tokio::time::timeout(Duration::from_secs(30), async {
            while let Some(b) = out.recv().await {
                seen.push_str(&String::from_utf8_lossy(&b));
                if seen.contains("symoi-42") {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        assert!(ok, "output: {seen}");
        proc_.terminate().await;
    }
}
