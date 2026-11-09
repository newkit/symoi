//! Live network packet capture for the Network Analysis page.
//!
//! Runs tshark (Wireshark's CLI) or tcpdump on a monitored server over a
//! direct SSH connection (mirroring the connection data the ansible runner
//! uses) and streams the output lines to every connected browser through a
//! broadcast channel that the `/api/net-analysis/stream` SSE endpoint
//! forwards. One capture per server at a time; captures are killed when
//! stopped, when the server is started again, or automatically after
//! [`MAX_CAPTURE_SECS`]. Killing the local ssh process closes the
//! connection, which makes sshd send SIGHUP to the remote capture process.

use crate::ansible::Target;
use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use serde::Serialize;
use std::{
    collections::HashMap,
    io::Write,
    os::unix::fs::PermissionsExt,
    process::Stdio,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::broadcast,
};

/// Captures are stopped automatically after this time (runaway protection).
pub const MAX_CAPTURE_SECS: u64 = 900;
/// Lines kept per capture for (re)connecting browsers.
const MAX_HISTORY: usize = 2000;
/// Capacity of the event broadcast channel (SSE consumers).
const EVENT_BUFFER: usize = 4096;
/// Timeout of the one-shot SSH commands (interface/tool probe).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CaptureEvent {
    Line {
        server_id: i64,
        server_name: String,
        /// resolved tool: tshark or tcpdump
        tool: String,
        /// true for stderr (banners, errors)
        err: bool,
        text: String,
        /// capture time of the packet on the controller clock, RFC3339 with
        /// milliseconds – the only timestamp shown; remote timestamps are
        /// anchored onto it (see `sync_packet_line`)
        ts: String,
        /// global sequence number (used to replay/deduplicate history)
        seq: u64,
    },
    Status {
        server_id: i64,
        server_name: String,
        /// starting | running | stopped | error | timeout
        state: String,
        detail: String,
    },
}

fn seq_of(ev: &CaptureEvent) -> u64 {
    match ev {
        CaptureEvent::Line { seq, .. } => *seq,
        CaptureEvent::Status { .. } => 0,
    }
}

// ---------------------------------------------------------------------------
// Result types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NetInterface {
    pub name: String,
    pub addresses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProbeTools {
    pub tshark: bool,
    pub tcpdump: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProbeResult {
    pub interfaces: Vec<NetInterface>,
    pub tools: ProbeTools,
    pub error: Option<String>,
}

/// A running capture, as reported by `GET /net-analysis/state`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CaptureInfo {
    pub server_id: i64,
    pub server_name: String,
    pub tool: String,
    pub interface: String,
    pub filter: String,
    pub started_at: DateTime<Utc>,
}

/// Everything needed to start a capture.
#[derive(Debug, Clone)]
pub struct StartConfig {
    pub server_id: i64,
    pub server_name: String,
    pub target: Target,
    /// auto | tshark | tcpdump ("auto" prefers tshark, falls back to tcpdump)
    pub tool: String,
    pub interface: String,
    pub filter: String,
    pub host_key_checking: bool,
}

// ---------------------------------------------------------------------------
// Manager
// ---------------------------------------------------------------------------

struct CaptureHandle {
    info: CaptureInfo,
    pid: u32,
    stop_requested: AtomicBool,
    /// recent line events for (re)connecting browsers
    history: Arc<Mutex<Vec<CaptureEvent>>>,
}

struct ManagerInner {
    captures: Mutex<HashMap<i64, Arc<CaptureHandle>>>,
    events: broadcast::Sender<CaptureEvent>,
    seq: Arc<AtomicU64>,
}

impl ManagerInner {
    fn send(&self, ev: CaptureEvent) {
        // no SSE consumers is fine – the page simply is not open
        let _ = self.events.send(ev);
    }
}

#[derive(Clone)]
pub struct CaptureManager {
    inner: Arc<ManagerInner>,
}

impl Default for CaptureManager {
    fn default() -> Self {
        Self::new()
    }
}

impl CaptureManager {
    pub fn new() -> Self {
        let (events, _rx) = broadcast::channel(EVENT_BUFFER);
        Self {
            inner: Arc::new(ManagerInner {
                captures: Mutex::new(HashMap::new()),
                events,
                seq: Arc::new(AtomicU64::new(0)),
            }),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CaptureEvent> {
        self.inner.events.subscribe()
    }

    pub fn current_seq(&self) -> u64 {
        self.inner.seq.load(Ordering::SeqCst)
    }

    /// Line events of all running captures up to `upto`, in capture order.
    pub fn history_snapshot(&self, upto: u64) -> Vec<CaptureEvent> {
        let map = self.inner.captures.lock().unwrap();
        let mut out: Vec<CaptureEvent> = map
            .values()
            .flat_map(|c| {
                c.history
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|e| seq_of(e) <= upto)
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .collect();
        out.sort_by_key(seq_of);
        out
    }

    pub fn list(&self) -> Vec<CaptureInfo> {
        let map = self.inner.captures.lock().unwrap();
        let mut list: Vec<CaptureInfo> = map.values().map(|c| c.info.clone()).collect();
        list.sort_by_key(|c| c.server_id);
        list
    }

    /// Stop captures; an empty slice stops all. Returns the stopped ids.
    pub fn stop(&self, ids: &[i64]) -> Vec<i64> {
        let mut map = self.inner.captures.lock().unwrap();
        let victims: Vec<Arc<CaptureHandle>> = if ids.is_empty() {
            map.values().cloned().collect()
        } else {
            ids.iter().filter_map(|id| map.get(id).cloned()).collect()
        };
        for v in &victims {
            v.stop_requested.store(true, Ordering::SeqCst);
            // SIGTERM to ssh: the connection closes and sshd sends SIGHUP to
            // the remote capture process (the pid is not reused: the child
            // stays a zombie until the supervisor reaps it).
            unsafe { libc::kill(v.pid as i32, libc::SIGTERM) };
            // remove immediately so state/stop are consistent; the supervisor
            // emits the final status event and skips its own removal
            map.remove(&v.info.server_id);
        }
        victims.iter().map(|v| v.info.server_id).collect()
    }

    /// Start (or restart) the capture for one server. Returns the info of
    /// the started capture (with the resolved tool).
    pub async fn start(&self, cfg: StartConfig) -> Result<CaptureInfo, String> {
        let tool = match cfg.tool.as_str() {
            "tshark" | "tcpdump" => cfg.tool.clone(),
            _ => {
                // "auto": prefer tshark, fall back to tcpdump
                let probe = probe(&cfg.target, cfg.host_key_checking).await;
                if probe.tools.tshark {
                    "tshark".to_string()
                } else if probe.tools.tcpdump {
                    "tcpdump".to_string()
                } else {
                    return Err("neither tshark (Wireshark) nor tcpdump is installed on the server".into());
                }
            }
        };

        let become_pw = cfg
            .target
            .use_become
            .then(|| cfg.target.become_password.clone())
            .flatten()
            .filter(|p| !p.is_empty());
        let remote = capture_command(&tool, &cfg.interface, &cfg.filter, cfg.target.use_become, become_pw.is_some());
        let prep = prepare_ssh(&cfg.target, cfg.host_key_checking, &remote).map_err(|e| e.to_string())?;

        let mut child = ssh_command(&prep.argv).spawn().map_err(|e| spawn_error(&prep.argv[0], e))?;
        // sudo -S reads the password from stdin (a single write, then EOF)
        if let Some(pw) = become_pw {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(pw.as_bytes()).await;
                let _ = stdin.write_all(b"\n").await;
            }
        } else {
            drop(child.stdin.take());
        }
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let pid = child.id().expect("child pid");

        let handle = Arc::new(CaptureHandle {
            info: CaptureInfo {
                server_id: cfg.server_id,
                server_name: cfg.server_name.clone(),
                tool: tool.clone(),
                interface: cfg.interface.clone(),
                filter: cfg.filter.clone(),
                started_at: Utc::now(),
            },
            pid,
            stop_requested: AtomicBool::new(false),
            history: Arc::new(Mutex::new(Vec::new())),
        });

        // replace a still running capture of the same server
        {
            let mut map = self.inner.captures.lock().unwrap();
            if let Some(old) = map.insert(cfg.server_id, handle.clone()) {
                old.stop_requested.store(true, Ordering::SeqCst);
                unsafe { libc::kill(old.pid as i32, libc::SIGTERM) };
            }
        }

        let detail = if cfg.filter.is_empty() {
            format!("{tool} on {}", cfg.interface)
        } else {
            format!("{tool} on {} – filter {}", cfg.interface, cfg.filter)
        };
        self.inner.send(CaptureEvent::Status {
            server_id: cfg.server_id,
            server_name: cfg.server_name.clone(),
            state: "running".into(),
            detail,
        });

        let mgr = self.clone();
        let info = handle.info.clone();
        // keep temp files (key, sshpass password) alive for the capture
        tokio::spawn(async move {
            mgr.supervise(handle, child, stdout, stderr, prep).await;
        });
        Ok(info)
    }

    /// Reads both streams until EOF, enforces the capture timeout and emits
    /// the final status event.
    async fn supervise(
        &self,
        handle: Arc<CaptureHandle>,
        mut child: Child,
        stdout: tokio::process::ChildStdout,
        stderr: tokio::process::ChildStderr,
        _keep: SshPrep,
    ) {
        let hist = handle.history.clone();
        let tx = self.inner.events.clone();
        let seq = self.inner.seq.clone();
        let (sid, sname, tool) = (handle.info.server_id, handle.info.server_name.clone(), handle.info.tool.clone());
        let last_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        // clock offset of this capture, anchored on the first timestamped
        // packet line (see `sync_packet_line`)
        let sync: Arc<Mutex<Option<i64>>> = Arc::new(Mutex::new(None));

        let both = async {
            tokio::join!(
                pump(
                    stdout,
                    false,
                    PumpCtx { tx: &tx, server_id: sid, server_name: &sname, tool: &tool, hist: &hist, seq: &seq, sync: Some(&sync) },
                    None,
                ),
                pump(
                    stderr,
                    true,
                    PumpCtx { tx: &tx, server_id: sid, server_name: &sname, tool: &tool, hist: &hist, seq: &seq, sync: None },
                    Some(&last_err),
                ),
            )
        };
        tokio::pin!(both);

        let mut timed_out = false;
        tokio::select! {
            _ = &mut both => {}
            _ = tokio::time::sleep(Duration::from_secs(MAX_CAPTURE_SECS)) => {
                timed_out = true;
                unsafe { libc::kill(handle.pid as i32, libc::SIGTERM) };
                // drain remaining buffered lines (readers end on EOF)
                let _ = tokio::time::timeout(Duration::from_secs(5), &mut both).await;
            }
        }

        let code = child.wait().await.ok().and_then(|s| s.code());
        // remove from the map while holding the lock, so stop() can never
        // target a reaped (possibly reused) pid
        {
            let mut map = self.inner.captures.lock().unwrap();
            if map.get(&sid).is_some_and(|c| Arc::ptr_eq(c, &handle)) {
                map.remove(&sid);
            }
        }

        let last_err = last_err.lock().unwrap().clone();
        let (state, detail) = if handle.stop_requested.load(Ordering::SeqCst) {
            ("stopped", "stopped".to_string())
        } else if timed_out {
            ("timeout", format!("auto-stopped after {} minutes", MAX_CAPTURE_SECS / 60))
        } else if code.is_some_and(|c| c != 0) {
            let why = last_err.unwrap_or_else(|| format!("exit code {}", code.unwrap_or(-1)));
            ("error", format!("capture failed: {why}"))
        } else {
            ("stopped", "capture ended".to_string())
        };
        self.inner.send(CaptureEvent::Status {
            server_id: sid,
            server_name: sname.clone(),
            state: state.into(),
            detail,
        });
    }
}

/// Everything one output stream pump needs to emit line events.
struct PumpCtx<'a> {
    tx: &'a broadcast::Sender<CaptureEvent>,
    server_id: i64,
    server_name: &'a str,
    tool: &'a str,
    hist: &'a Mutex<Vec<CaptureEvent>>,
    seq: &'a AtomicU64,
    /// per-capture clock offset for time synchronization (stdout only)
    sync: Option<&'a Mutex<Option<i64>>>,
}

/// Read lines from one capture stream, tagging each with a sequence number
/// and buffering it in the capture history for reconnecting browsers.
/// Packet lines (stdout) get their timestamp synchronized – see
/// [`sync_packet_line`].
async fn pump<R: tokio::io::AsyncRead + Unpin>(
    reader: R,
    err: bool,
    ctx: PumpCtx<'_>,
    last_err: Option<&Mutex<Option<String>>>,
) {
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.is_empty() {
            continue;
        }
        if let Some(le) = last_err {
            *le.lock().unwrap() = Some(line.clone());
        }
        let now = Utc::now();
        let (text, ts) = match ctx.sync.and_then(|sync| sync_packet_line(now.timestamp_millis(), &line, sync)) {
            Some((text, ms)) => (
                text,
                Utc.timestamp_millis_opt(ms)
                    .single()
                    .unwrap_or(now)
                    .to_rfc3339_opts(SecondsFormat::Millis, true),
            ),
            // no packet timestamp (banners, errors, stderr): receive time
            None => (line.clone(), now.to_rfc3339_opts(SecondsFormat::Millis, true)),
        };
        let ev = CaptureEvent::Line {
            server_id: ctx.server_id,
            server_name: ctx.server_name.to_string(),
            tool: ctx.tool.to_string(),
            err,
            text,
            ts,
            seq: ctx.seq.fetch_add(1, Ordering::SeqCst) + 1,
        };
        let _ = ctx.tx.send(ev.clone());
        let mut h = ctx.hist.lock().unwrap();
        h.push(ev);
        if h.len() > MAX_HISTORY {
            let drop = h.len() - MAX_HISTORY;
            h.drain(0..drop);
        }
    }
}

// ---------------------------------------------------------------------------
// Time synchronization
// ---------------------------------------------------------------------------

/// Split a leading packet timestamp "YYYY-MM-DD[ T]HH:MM:SS[.ffffff]" (as
/// printed by `tcpdump -tt` / `tshark -t ad`) into the rest of the line and
/// milliseconds since the epoch. The timestamp is interpreted *as if it were
/// UTC* – its actual time zone does not matter, because only the constant
/// offset to the controller clock is ever used (anchored per capture).
fn split_packet_ts(text: &str) -> Option<(&str, i64)> {
    let b = text.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || (b[10] != b' ' && b[10] != b'T') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let head = format!("{} {}", &text[..10], &text[11..19]);
    let naive = chrono::NaiveDateTime::parse_from_str(&head, "%Y-%m-%d %H:%M:%S").ok()?;
    let mut ms = naive.and_utc().timestamp_millis();
    let mut rest = &text[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            return None; // a lone dot is not a timestamp
        }
        // first three digits → milliseconds ("655123" → 655, "65" → 650)
        let d = &frac[..digits.min(3)];
        ms += d.parse::<i64>().ok()? * 10i64.pow(3 - d.len() as u32);
        rest = &rest[1 + digits..];
    }
    Some((rest.trim_start(), ms))
}

/// Map a packet line onto the controller clock and strip its remote
/// timestamp. Returns `None` for lines without a parseable timestamp.
///
/// Sync mechanism (see README "Network Analysis – time synchronization"):
/// every line carries exactly one absolute timestamp, taken on the Symoi
/// controller's clock – server clocks are never trusted, because they can
/// run fast/slow or live in another time zone. Instead, the *first*
/// timestamped packet line of a capture anchors a constant offset between
/// the server's printed timestamps and the controller clock:
///
///   offset = receive_time(first line) − remote_timestamp(first line)
///
/// which absorbs clock skew *and* time zone difference in one number. All
/// following timestamps are mapped as `remote + offset`. This keeps the
/// capture tool's sub-second precision and removes per-line transit jitter;
/// the residual error is the change of the SSH transit time since the
/// anchor line (milliseconds on a stable connection).
fn sync_packet_line(recv_ms: i64, line: &str, sync: &Mutex<Option<i64>>) -> Option<(String, i64)> {
    let (rest, remote_ms) = split_packet_ts(line)?;
    let mut s = sync.lock().unwrap();
    let offset = *s.get_or_insert(recv_ms - remote_ms);
    Some((rest.to_string(), remote_ms + offset))
}

// ---------------------------------------------------------------------------
// SSH plumbing
// ---------------------------------------------------------------------------

/// Local ssh invocation incl. temp files that must outlive the spawn.
struct SshPrep {
    argv: Vec<String>,
    _key_file: Option<NamedTempFile>,
    _pass_file: Option<NamedTempFile>,
}

/// Build the controller-side ssh command the same way the ansible runner
/// does (key file / sshpass with a password file, ssh options).
fn prepare_ssh(target: &Target, host_key_checking: bool, remote_cmd: &str) -> anyhow::Result<SshPrep> {
    let mut argv: Vec<String> = Vec::new();
    let mut pass_file = None;
    if let Some(pw) = target.password.as_deref().filter(|p| !p.is_empty()) {
        let mut f = NamedTempFile::new()?;
        f.as_file().set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(pw.as_bytes())?;
        argv.extend(["sshpass".into(), "-f".into(), f.path().to_string_lossy().into_owned()]);
        pass_file = Some(f);
    }
    argv.push("ssh".into());
    argv.push("-T".into());
    argv.push("-p".into());
    argv.push(target.port.to_string());
    let mut key_file = None;
    if let Some(key) = target.private_key.as_deref().filter(|k| !k.is_empty()) {
        let mut f = NamedTempFile::new()?;
        f.as_file().set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(key.as_bytes())?;
        argv.push("-i".into());
        argv.push(f.path().to_string_lossy().into_owned());
        key_file = Some(f);
    }
    argv.extend(["-o".into(), "ConnectTimeout=15".into()]);
    argv.extend(["-o".into(), "ServerAliveInterval=15".into()]);
    argv.extend(["-o".into(), "LogLevel=ERROR".into()]);
    if !host_key_checking {
        argv.extend(["-o".into(), "StrictHostKeyChecking=no".into()]);
        argv.extend(["-o".into(), "UserKnownHostsFile=/dev/null".into()]);
    }
    argv.push(format!("{}@{}", target.user, target.host));
    argv.push(remote_cmd.to_string());
    Ok(SshPrep { argv, _key_file: key_file, _pass_file: pass_file })
}

fn ssh_command(argv: &[String]) -> Command {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // never leak a capture process if the supervisor task goes away
        .kill_on_drop(true);
    cmd
}

fn spawn_error(bin: &str, e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound && bin == "sshpass" {
        "sshpass is required on the controller for password authentication".to_string()
    } else if e.kind() == std::io::ErrorKind::NotFound {
        format!("{bin} is not installed on the controller")
    } else {
        format!("could not start {bin}: {e}")
    }
}

/// One-shot ssh command with all output collected.
async fn ssh_run(
    target: &Target,
    host_key_checking: bool,
    remote_cmd: &str,
    timeout: Duration,
) -> Result<(Option<i32>, String, String), String> {
    let prep = prepare_ssh(target, host_key_checking, remote_cmd).map_err(|e| e.to_string())?;
    let child = ssh_command(&prep.argv).stdin(Stdio::null()).spawn().map_err(|e| spawn_error(&prep.argv[0], e))?;
    // wait_with_output moves the child; on timeout the future (and with it
    // the child) is dropped, which kills the process (kill_on_drop)
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Err(_) => Err(format!("ssh to {}:{} timed out", target.host, target.port)),
        Ok(Err(e)) => Err(format!("ssh to {}:{} failed: {e}", target.host, target.port)),
        Ok(Ok(out)) => Ok((
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )),
    }
}

// ---------------------------------------------------------------------------
// Remote commands
// ---------------------------------------------------------------------------

/// POSIX single-quoting for a remote shell word.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Remote command that runs the capture tool. Everything user-supplied is
/// single-quoted, so no shell metacharacters can escape.
pub fn capture_command(tool: &str, interface: &str, filter: &str, use_become: bool, become_with_password: bool) -> String {
    let mut cmd = match tool {
        "tshark" => {
            // -l line buffered, -n no name resolution, -t ad absolute dates
            let mut c = format!("tshark -l -n -t ad -i {}", sh_quote(interface));
            if !filter.is_empty() {
                c.push_str(&format!(" -f {}", sh_quote(filter)));
            }
            c
        }
        _ => {
            // -l line buffered, -nn no name/port resolution (no DNS stalls), -tt wall clock
            let mut c = format!("tcpdump -l -nn -tt -i {}", sh_quote(interface));
            if !filter.is_empty() {
                c.push_str(&format!(" {}", sh_quote(filter)));
            }
            c
        }
    };
    if use_become {
        // -S reads the sudo password from stdin, -p '' suppresses the prompt
        cmd = if become_with_password {
            format!("sudo -S -p '' -- {cmd}")
        } else {
            format!("sudo -n -- {cmd}")
        };
    }
    cmd
}

/// One-shot remote command listing capture tools and interfaces.
/// `ip -o addr show` (Linux/iproute2) is preferred; systems without `ip`
/// (BSD: pfSense, OPNsense, …) fall back to `ifconfig -a`, announced with
/// a `+IFCONFIG` marker so the output can be parsed accordingly.
pub fn probe_command() -> &'static str {
    "command -v tshark >/dev/null 2>&1 && echo +TOOL tshark; \
     command -v tcpdump >/dev/null 2>&1 && echo +TOOL tcpdump; \
     if command -v ip >/dev/null 2>&1 && ip -o addr show 2>/dev/null; then :; \
     else echo +IFCONFIG; ifconfig -a; fi"
}

/// Parse interface listing output: `ip -o addr show` (no marker) or
/// `ifconfig -a` (after a `+IFCONFIG` marker).
pub fn parse_interfaces(out: &str) -> Vec<NetInterface> {
    if out.lines().any(|l| l.trim() == "+IFCONFIG") {
        parse_ifconfig(out)
    } else {
        parse_ip_o_addr(out)
    }
}

/// Parse `ip -o addr show` output into interfaces with their subnets.
/// Lines look like `2: ens3    inet 192.168.122.81/24 brd … scope global ens3`.
fn parse_ip_o_addr(out: &str) -> Vec<NetInterface> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for line in out.lines() {
        let mut f = line.split_whitespace();
        let (Some(_idx), Some(name), Some(family), Some(addr)) = (f.next(), f.next(), f.next(), f.next()) else {
            continue;
        };
        if family != "inet" && family != "inet6" {
            continue;
        }
        // vlan interfaces are printed as "eth0.100@eth0" – tcpdump wants the plain name
        let name = name.split('@').next().unwrap_or(name);
        let list = map.entry(name.to_string()).or_default();
        if !list.contains(&addr.to_string()) {
            list.push(addr.to_string());
        }
    }
    sorted_interfaces(map)
}

/// Parse `ifconfig -a` output (Linux net-tools and the BSDs): interface
/// headers start at column 0 ("em0: flags=…"), addresses are on the
/// indented continuation lines:
///   `inet 10.0.0.1 netmask 0xffffff00 broadcast …`   (BSD hex netmask)
///   `inet 192.168.1.5 netmask 255.255.255.0 …`       (Linux dotted netmask)
///   `inet6 fe80::1%em0 prefixlen 64 scopeid 0x1`
fn parse_ifconfig(out: &str) -> Vec<NetInterface> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let mut current: Option<String> = None;
    for line in out.lines() {
        if line.trim() == "+IFCONFIG" {
            continue;
        }
        let indented = line.starts_with(' ') || line.starts_with('\t');
        if !indented {
            // header line "name: flags=…"
            if let Some(name) = line.split(':').next().map(str::trim).filter(|n| is_ifname(n)) {
                map.entry(name.to_string()).or_default();
                current = Some(name.to_string());
                continue;
            }
        }
        let Some(name) = current.as_deref() else { continue };
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 2 {
            continue;
        }
        let cidr = match f[0] {
            "inet" => match kw_arg(&f, "netmask").as_deref().and_then(mask_to_prefix) {
                Some(plen) => format!("{}/{plen}", f[1]),
                None => f[1].to_string(),
            },
            "inet6" => {
                // strip the zone index of link-local addresses ("%em0")
                let addr = f[1].split('%').next().unwrap_or(f[1]);
                match kw_arg(&f, "prefixlen").and_then(|p| p.parse::<u8>().ok()) {
                    Some(plen) => format!("{addr}/{plen}"),
                    None => addr.to_string(),
                }
            }
            _ => continue,
        };
        let list = map.entry(name.to_string()).or_default();
        if !list.contains(&cidr) {
            list.push(cidr);
        }
    }
    sorted_interfaces(map)
}

/// Value following a keyword in a whitespace-split `ifconfig` line.
fn kw_arg(f: &[&str], kw: &str) -> Option<String> {
    f.iter().position(|&x| x == kw).and_then(|i| f.get(i + 1)).map(|s| s.to_string())
}

fn is_ifname(n: &str) -> bool {
    !n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'))
}

/// Netmask → prefix length: dotted decimal ("255.255.255.0", Linux) or
/// hexadecimal ("0xffffff00", BSD).
fn mask_to_prefix(mask: &str) -> Option<u8> {
    let bits = if let Some(hex) = mask.strip_prefix("0x").or_else(|| mask.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()?
    } else if mask.contains('.') {
        let parts: Vec<&str> = mask.split('.').collect();
        if parts.len() != 4 {
            return None;
        }
        let mut v: u32 = 0;
        for p in parts {
            let o = p.parse::<u32>().ok()?;
            if o > 255 {
                return None;
            }
            v = (v << 8) | o;
        }
        v
    } else {
        return None;
    };
    Some(bits.count_ones() as u8)
}

fn sorted_interfaces(map: HashMap<String, Vec<String>>) -> Vec<NetInterface> {
    let mut list: Vec<NetInterface> = map.into_iter().map(|(name, addresses)| NetInterface { name, addresses }).collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// Detect the capture tools and interfaces of a server over SSH.
pub async fn probe(target: &Target, host_key_checking: bool) -> ProbeResult {
    let run = async {
        let (code, stdout, stderr) = ssh_run(target, host_key_checking, probe_command(), PROBE_TIMEOUT).await?;
        let mut tools = ProbeTools { tshark: false, tcpdump: false };
        let mut ip_out = String::new();
        for line in stdout.lines() {
            match line.trim() {
                "+TOOL tshark" => tools.tshark = true,
                "+TOOL tcpdump" => tools.tcpdump = true,
                _ => {
                    ip_out.push_str(line);
                    ip_out.push('\n');
                }
            }
        }
        let interfaces = parse_interfaces(&ip_out);
        let error = if interfaces.is_empty() {
            Some(format!(
                "could not list interfaces: {}",
                first_line(&stderr).unwrap_or_else(|| match code {
                    Some(c) => format!("`ip -o addr show` exited with code {c}"),
                    None => "`ip -o addr show` was terminated".to_string(),
                })
            ))
        } else {
            None
        };
        Ok(ProbeResult { interfaces, tools, error })
    };
    run.await.unwrap_or_else(|e| ProbeResult {
        interfaces: vec![],
        tools: ProbeTools { tshark: false, tcpdump: false },
        error: Some(e),
    })
}

fn first_line(s: &str) -> Option<String> {
    s.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_string)
}

// ---------------------------------------------------------------------------
// Validation (API input)
// ---------------------------------------------------------------------------

pub fn validate_filter(f: &str) -> Result<(), String> {
    if f.len() > 500 {
        Err("filter is too long (max 500 characters)".into())
    } else if f.chars().any(|c| c.is_control()) {
        Err("filter must not contain control characters".into())
    } else {
        Ok(())
    }
}

pub fn validate_interface(i: &str) -> Result<(), String> {
    if i.is_empty() {
        Ok(())
    } else if i.len() > 64 || !i.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '@')) {
        Err("interface must be a valid interface name".into())
    } else {
        Ok(())
    }
}

pub fn validate_tool(t: &str) -> Result<(), String> {
    if matches!(t, "auto" | "tshark" | "tcpdump") {
        Ok(())
    } else {
        Err("tool must be auto, tshark or tcpdump".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_quoting_is_injection_safe() {
        assert_eq!(sh_quote("port 443"), "'port 443'");
        assert_eq!(sh_quote("host 127.0.0.1"), "'host 127.0.0.1'");
        // a single quote must not end the quoted string
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
        assert_eq!(sh_quote("'; rm -rf /; '"), r"''\''; rm -rf /; '\'''");
    }

    #[test]
    fn capture_commands() {
        assert_eq!(capture_command("tcpdump", "eth0", "", false, false), "tcpdump -l -nn -tt -i 'eth0'");
        assert_eq!(
            capture_command("tcpdump", "eth0", "port 443", false, false),
            "tcpdump -l -nn -tt -i 'eth0' 'port 443'"
        );
        assert_eq!(
            capture_command("tshark", "ens3", "not port 22", false, false),
            "tshark -l -n -t ad -i 'ens3' -f 'not port 22'"
        );
        assert_eq!(
            capture_command("tshark", "any", "", true, true),
            "sudo -S -p '' -- tshark -l -n -t ad -i 'any'"
        );
        assert_eq!(capture_command("tcpdump", "eth0", "", true, false), "sudo -n -- tcpdump -l -nn -tt -i 'eth0'");
        // vlan interface names survive quoting
        assert!(capture_command("tcpdump", "eth0.100", "", false, false).contains("-i 'eth0.100'"));
    }

    #[test]
    fn parses_ip_o_addr() {
        let out = "\
1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever preferred_lft forever
1: lo    inet6 ::1/128 scope host lo\\       valid_lft forever preferred_lft forever
2: ens3    inet 192.168.122.81/24 brd 192.168.122.255 scope global ens3\\       valid_lft forever preferred_lft forever
2: ens3    inet6 fe80::5054:ff:fe9c:6a8b/64 scope link\\       valid_lft forever preferred_lft forever
3: eth0.100@eth0    inet 10.0.100.5/24 scope global eth0.100\\       valid_lft forever preferred_lft forever";
        let ifaces = parse_interfaces(out);
        assert_eq!(ifaces.len(), 3);
        assert_eq!(ifaces[0].name, "ens3");
        assert_eq!(ifaces[0].addresses, vec!["192.168.122.81/24".to_string(), "fe80::5054:ff:fe9c:6a8b/64".to_string()]);
        assert_eq!(ifaces[1].name, "eth0.100", "vlan parent suffix is stripped");
        assert_eq!(ifaces[1].addresses, vec!["10.0.100.5/24".to_string()]);
        assert_eq!(ifaces[2].name, "lo");
        assert_eq!(ifaces[2].addresses.len(), 2);
        assert!(parse_interfaces("").is_empty());
        assert!(parse_interfaces("garbage\nalso garbage").is_empty());
    }

    #[test]
    fn parses_bsd_ifconfig() {
        // FreeBSD style (pfSense / OPNsense): hex netmasks, %zone on inet6
        let out = "\
em0: flags=8843<UP,BROADCAST,RUNNING,SIMPLEX,MULTICAST> metric 0 mtu 1500
        options=81249b<RXCSUM,TXCSUM,VLAN_MTU>
        ether 08:00:27:00:00:01
        inet 192.168.1.10 netmask 0xffffff00 broadcast 192.168.1.255
        inet 192.168.1.11 netmask 0xffffff00 broadcast 192.168.1.255
        inet6 fe80::a00:27ff:fe00:1%em0 prefixlen 64 scopeid 0x1
        media: Ethernet autoselect (1000baseT <full-duplex>)
        status: active
lo0: flags=8049<UP,LOOPBACK,RUNNING,MULTICAST> metric 0 mtu 16384
        inet 127.0.0.1 netmask 0xff000000
        inet6 ::1 prefixlen 128
vtnet0: flags=8843<UP,BROADCAST,RUNNING,SIMPLEX,MULTICAST> metric 0 mtu 1500
        inet 10.2.0.1 netmask 0xfffffff0 broadcast 10.2.0.15";
        let ifaces = parse_ifconfig(out);
        assert_eq!(ifaces.len(), 3, "{ifaces:?}");
        assert_eq!(ifaces[0].name, "em0");
        assert_eq!(
            ifaces[0].addresses,
            vec!["192.168.1.10/24".to_string(), "192.168.1.11/24".to_string(), "fe80::a00:27ff:fe00:1/64".to_string()],
            "hex netmask → prefix, %zone stripped"
        );
        assert_eq!(ifaces[1].name, "lo0");
        assert_eq!(ifaces[1].addresses, vec!["127.0.0.1/8".to_string(), "::1/128".to_string()]);
        assert_eq!(ifaces[2].name, "vtnet0");
        assert_eq!(ifaces[2].addresses, vec!["10.2.0.1/28".to_string()]);
        // marker line is skipped, dispatch picks ifconfig when present
        let ifaces = parse_interfaces(&format!("+IFCONFIG\n{out}"));
        assert_eq!(ifaces.len(), 3, "dispatch through the +IFCONFIG marker");
    }

    #[test]
    fn parses_linux_ifconfig() {
        // Linux net-tools style: dotted netmasks
        let out = "\
eth0: flags=4163<UP,BROADCAST,RUNNING,MULTICAST>  mtu 1500
        inet 192.168.122.81  netmask 255.255.255.0  broadcast 192.168.122.255
        inet6 fe80::5054:ff:fe9c:6a8b  prefixlen 64  scopeid 0x2<link>
        ether 52:54:00:9c:6a:8b  txqueuelen 1000  (Ethernet)
lo: flags=73<UP,LOOPBACK,RUNNING>  mtu 65536
        inet 127.0.0.1  netmask 255.0.0.0";
        let ifaces = parse_ifconfig(out);
        assert_eq!(ifaces.len(), 2, "{ifaces:?}");
        assert_eq!(ifaces[0].name, "eth0");
        assert_eq!(ifaces[0].addresses, vec!["192.168.122.81/24".to_string(), "fe80::5054:ff:fe9c:6a8b/64".to_string()]);
        assert_eq!(ifaces[1].addresses, vec!["127.0.0.1/8".to_string()]);
    }

    #[test]
    fn mask_to_prefix_lengths() {
        assert_eq!(mask_to_prefix("255.255.255.0"), Some(24));
        assert_eq!(mask_to_prefix("255.0.0.0"), Some(8));
        assert_eq!(mask_to_prefix("255.255.255.255"), Some(32));
        assert_eq!(mask_to_prefix("0xffffff00"), Some(24));
        assert_eq!(mask_to_prefix("0xfffffff0"), Some(28));
        assert_eq!(mask_to_prefix("0xff000000"), Some(8));
        assert_eq!(mask_to_prefix("bogus"), None);
        assert_eq!(mask_to_prefix("255.255.255"), None);
    }

    #[test]
    fn splits_packet_timestamps() {
        let ms = |s: &str| {
            chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
                .unwrap()
                .and_utc()
                .timestamp_millis()
        };
        let base = ms("2026-11-09 21:26:39");
        // tcpdump -tt and tshark -t ad, with/without fractional seconds
        assert_eq!(split_packet_ts("2026-11-09 21:26:39.655123 IP 10.0.0.1 > 10.0.0.2"), Some(("IP 10.0.0.1 > 10.0.0.2", base + 655)));
        assert_eq!(split_packet_ts("2026-11-09T21:26:39.655 x"), Some(("x", base + 655)));
        assert_eq!(split_packet_ts("2026-11-09 21:26:39.65 x"), Some(("x", base + 650)));
        assert_eq!(split_packet_ts("2026-11-09 21:26:39 x"), Some(("x", base)));
        assert_eq!(split_packet_ts("2026-11-09 21:26:39"), Some(("", base)));
        // not timestamps
        assert_eq!(split_packet_ts("no timestamp here"), None);
        assert_eq!(split_packet_ts("GET /2026-11-09 21:26:39"), None);
        assert_eq!(split_packet_ts("2026-13-99 21:26:39 x"), None, "invalid date rejected by the parser");
        assert_eq!(split_packet_ts("2026-11-09 21:26:39. x"), None, "lone dot");
    }

    #[test]
    fn sync_anchors_the_offset_per_capture() {
        let sync = Mutex::new(None);
        // The server clock runs 1 hour ahead and prints a different time
        // zone – both are absorbed by the anchored offset.
        let first = "2026-11-09 22:26:39.500 IP a > b";
        let (text, ms) = sync_packet_line(1_000_000, first, &sync).unwrap();
        assert_eq!(text, "IP a > b", "timestamp is stripped from the text");
        assert_eq!(ms, 1_000_000, "the anchor line maps to its own receive time");
        // one second of remote time maps to one second of controller time,
        // regardless of when the line arrives (transit jitter is removed)
        let (_, ms2) = sync_packet_line(1_000_900, "2026-11-09 22:26:40.500 IP a > b", &sync).unwrap();
        assert_eq!(ms2, 1_001_000);
        let (_, ms3) = sync_packet_line(1_000_950, "2026-11-09 22:26:41.250 IP a > b", &sync).unwrap();
        assert_eq!(ms3, 1_001_750);
        // lines without a timestamp are not synchronized (receive time)
        assert!(sync_packet_line(1_000_000, "tcpdump: listening on eth0", &sync).is_none());
        // a second capture gets its own anchor
        let sync2 = Mutex::new(None);
        let (_, ms4) = sync_packet_line(5_000_000, "2026-11-09 10:00:00.000 IP a > b", &sync2).unwrap();
        assert_eq!(ms4, 5_000_000);
    }

    #[test]
    fn parses_probe_output() {
        // (markers + ip output are separated by the probe command itself)
        let combined = "+TOOL tcpdump\n+TOOL tshark\n2: ens3    inet 10.1.2.3/24 scope global ens3\n";
        let mut tools = ProbeTools { tshark: false, tcpdump: false };
        let mut ip = String::new();
        for line in combined.lines() {
            match line.trim() {
                "+TOOL tshark" => tools.tshark = true,
                "+TOOL tcpdump" => tools.tcpdump = true,
                _ => {
                    ip.push_str(line);
                    ip.push('\n');
                }
            }
        }
        assert!(tools.tshark && tools.tcpdump);
        assert_eq!(parse_interfaces(&ip)[0].name, "ens3");
    }

    #[test]
    fn validates_user_input() {
        assert!(validate_filter("").is_ok());
        assert!(validate_filter("port 443 and host 10.0.0.0/8").is_ok());
        assert!(validate_filter(&"x".repeat(501)).is_err());
        assert!(validate_filter("a\nb").is_err());
        assert!(validate_filter("a\u{0}b").is_err());
        assert!(validate_interface("").is_ok());
        assert!(validate_interface("eth0").is_ok());
        assert!(validate_interface("eth0.100@eth0").is_ok());
        assert!(validate_interface("eth0; rm -rf /").is_err());
        assert!(validate_interface(&"x".repeat(65)).is_err());
        assert!(validate_tool("auto").is_ok());
        assert!(validate_tool("tshark").is_ok());
        assert!(validate_tool("tcpdump").is_ok());
        assert!(validate_tool("nmap").is_err());
    }
}
