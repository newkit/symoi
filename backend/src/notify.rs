//! Notifications (SPECIFICATION § 12.6): channels (email, webhook, ntfy,
//! gotify) and the notifier loop.
//!
//! Every `TICK` the notifier evaluates the status of all enabled servers.
//! Unmuted issues pass a debounce (present / absent for `DEBOUNCE_SECS`)
//! and are compared per channel (issues at or above its minimum severity)
//! with what the channel reported last (`notification_state`):
//! - new issues → "problem"
//! - none left → "recovery" (when enabled)
//! - unchanged open issues → "reminder" every `repeat_minutes`
//!
//! A failed delivery is retried after `RETRY_AFTER_SECS`; every attempt is
//! logged in `notification_log`. Quiet hours (local time of the Symoi host)
//! hold back messages; what changed meanwhile is sent afterwards.

use crate::{
    db,
    models::ServerRow,
    settings,
    status::{Issue, IssueSeverity},
};
use chrono::{DateTime, Duration, Local, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{types::Json, PgPool};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub const TICK: std::time::Duration = std::time::Duration::from_secs(30);
/// An issue must be present (or gone) this long before it is notified.
pub const DEBOUNCE_SECS: i64 = 60;
/// Pause after a failed delivery before the next attempt for the same server.
pub const RETRY_AFTER_SECS: i64 = 300;
const SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

// ---------------------------------------------------------------------------
// channels and their settings
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelKind {
    Email,
    Webhook,
    Ntfy,
    Gotify,
}

impl ChannelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Webhook => "webhook",
            Self::Ntfy => "ntfy",
            Self::Gotify => "gotify",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Email, Self::Webhook, Self::Ntfy, Self::Gotify].into_iter().find(|k| k.as_str() == s)
    }

    /// Config fields holding secrets: stored, never returned by the API.
    pub fn secret_fields(self) -> &'static [&'static str] {
        match self {
            Self::Email => &["password"],
            Self::Webhook => &["authorization"],
            Self::Ntfy | Self::Gotify => &["token"],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmailConfig {
    pub host: String,
    /// default: 465 (tls), 587 (starttls), 25 (none)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// starttls | tls | none
    #[serde(default = "default_security")]
    pub security: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    pub from: String,
    pub to: Vec<String>,
}

fn default_security() -> String {
    "starttls".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebhookConfig {
    pub url: String,
    /// value of the Authorization header, e.g. "Bearer …"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorization: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NtfyConfig {
    #[serde(default = "default_ntfy")]
    pub server: String,
    pub topic: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

fn default_ntfy() -> String {
    "https://ntfy.sh".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GotifyConfig {
    pub url: String,
    pub token: String,
}

fn has_control(s: &str) -> bool {
    s.chars().any(char::is_control)
}

fn opt(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn check_url(field: &str, u: &str) -> Result<String, String> {
    let u = u.trim().trim_end_matches('/').to_string();
    let parsed = reqwest::Url::parse(&u).map_err(|e| format!("{field}: invalid URL ({e})"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(format!("{field}: an http:// or https:// URL is required"));
    }
    Ok(u)
}

fn check_no_control(fields: &[(&str, &Option<String>)]) -> Result<(), String> {
    for (name, v) in fields {
        if v.as_deref().is_some_and(has_control) {
            return Err(format!("{name} must not contain control characters"));
        }
    }
    Ok(())
}

/// Validates and normalizes the settings of a channel (after the secrets
/// were merged in, see `merge_secrets`).
pub fn validate_config(kind: ChannelKind, v: &Value) -> Result<Value, String> {
    let err = |e: serde_json::Error| format!("invalid {} settings: {e}", kind.as_str());
    let out = match kind {
        ChannelKind::Email => {
            let mut c: EmailConfig = serde_json::from_value(v.clone()).map_err(err)?;
            c.host = c.host.trim().to_string();
            if c.host.is_empty() || c.host.contains(char::is_whitespace) || c.host.starts_with('-') || has_control(&c.host) {
                return Err("host: an SMTP server name is required".into());
            }
            if !matches!(c.security.as_str(), "starttls" | "tls" | "none") {
                return Err("security must be starttls, tls or none".into());
            }
            if c.port == Some(0) {
                return Err("port must be 1–65535".into());
            }
            c.username = opt(c.username);
            c.password = c.password.filter(|p| !p.is_empty());
            check_no_control(&[("username", &c.username), ("password", &c.password)])?;
            c.from = c.from.trim().to_string();
            c.from.parse::<lettre::message::Mailbox>().map_err(|e| format!("from: invalid address ({e})"))?;
            c.to = c.to.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
            if c.to.is_empty() || c.to.len() > 20 {
                return Err("to: 1 to 20 recipients are required".into());
            }
            for t in &c.to {
                t.parse::<lettre::message::Mailbox>().map_err(|e| format!("to: invalid address '{t}' ({e})"))?;
            }
            serde_json::to_value(c)
        }
        ChannelKind::Webhook => {
            let mut c: WebhookConfig = serde_json::from_value(v.clone()).map_err(err)?;
            c.url = check_url("url", &c.url)?;
            c.authorization = opt(c.authorization);
            check_no_control(&[("authorization", &c.authorization)])?;
            serde_json::to_value(c)
        }
        ChannelKind::Ntfy => {
            let mut c: NtfyConfig = serde_json::from_value(v.clone()).map_err(err)?;
            c.server = check_url("server", if c.server.trim().is_empty() { "https://ntfy.sh" } else { &c.server })?;
            c.topic = c.topic.trim().to_string();
            if c.topic.is_empty() || c.topic.len() > 64 || !c.topic.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
                return Err("topic: 1–64 characters A–Z, a–z, 0–9, - and _".into());
            }
            c.token = opt(c.token);
            check_no_control(&[("token", &c.token)])?;
            serde_json::to_value(c)
        }
        ChannelKind::Gotify => {
            let mut c: GotifyConfig = serde_json::from_value(v.clone()).map_err(err)?;
            c.url = check_url("url", &c.url)?;
            c.token = c.token.trim().to_string();
            if c.token.is_empty() || has_control(&c.token) {
                return Err("token: the application token is required".into());
            }
            serde_json::to_value(c)
        }
    };
    out.map_err(|e| e.to_string())
}

/// Secrets left out (or null) in an update keep their stored value; an
/// empty string removes them.
pub fn merge_secrets(kind: ChannelKind, new: &mut Value, old: Option<&Value>) {
    let Some(obj) = new.as_object_mut() else { return };
    for f in kind.secret_fields() {
        match obj.get(*f) {
            None | Some(Value::Null) => match old.and_then(|o| o.get(*f)).filter(|v| !v.is_null()) {
                Some(v) => {
                    obj.insert((*f).to_string(), v.clone());
                }
                None => {
                    obj.remove(*f);
                }
            },
            Some(Value::String(s)) if s.is_empty() => {
                obj.remove(*f);
            }
            _ => {}
        }
    }
}

/// The settings without secrets plus the names of the secrets that are set.
pub fn public_config(kind: ChannelKind, v: &Value) -> (Value, Vec<String>) {
    let mut out = v.clone();
    let mut set = Vec::new();
    if let Some(obj) = out.as_object_mut() {
        for f in kind.secret_fields() {
            if obj.remove(*f).is_some_and(|v| !v.is_null()) {
                set.push((*f).to_string());
            }
        }
    }
    (out, set)
}

pub fn parse_hhmm(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

/// Whether `t` lies in the quiet hours `start`..`end` (may wrap midnight;
/// equal times = no quiet hours).
pub fn in_quiet_hours(start: NaiveTime, end: NaiveTime, t: NaiveTime) -> bool {
    if start == end {
        false
    } else if start < end {
        t >= start && t < end
    } else {
        t >= start || t < end
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ChannelRow {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub config: Json<Value>,
    pub min_severity: String,
    pub notify_recovery: bool,
    pub repeat_minutes: Option<i32>,
    pub quiet_start: Option<String>,
    pub quiet_end: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub const CHANNEL_COLS: &str =
    "id, name, kind, enabled, config, min_severity, notify_recovery, repeat_minutes, quiet_start, quiet_end, created_at";

impl ChannelRow {
    pub fn kind(&self) -> Option<ChannelKind> {
        ChannelKind::parse(&self.kind)
    }

    fn min_severity(&self) -> IssueSeverity {
        if self.min_severity == "critical" {
            IssueSeverity::Critical
        } else {
            IssueSeverity::Warning
        }
    }

    fn quiet_at(&self, t: NaiveTime) -> bool {
        match (self.quiet_start.as_deref().and_then(parse_hhmm), self.quiet_end.as_deref().and_then(parse_hhmm)) {
            (Some(s), Some(e)) => in_quiet_hours(s, e, t),
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------
// issues, debounce, decisions
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IssueOut {
    pub severity: IssueSeverity,
    pub category: String,
    pub subject: Option<String>,
    pub message: String,
}

impl From<&Issue> for IssueOut {
    fn from(i: &Issue) -> Self {
        Self { severity: i.severity, category: i.category.clone(), subject: i.subject.clone(), message: i.message.clone() }
    }
}

fn sev_str(s: IssueSeverity) -> &'static str {
    match s {
        IssueSeverity::Warning => "warning",
        IssueSeverity::Critical => "critical",
    }
}

/// Identity of an issue: the message contains changing values (91 % → 92 %)
/// and is not part of it; a changed severity is a new issue.
pub fn issue_key(i: &IssueOut) -> String {
    format!("{}|{}|{}", i.category, i.subject.as_deref().unwrap_or(""), sev_str(i.severity))
}

/// Critical first, then by category and subject.
fn sort_issues(v: &mut [IssueOut]) {
    v.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| a.category.cmp(&b.category)).then_with(|| a.subject.cmp(&b.subject)));
}

struct Seen {
    first: DateTime<Utc>,
    last: DateTime<Utc>,
    issue: IssueOut,
}

/// Remembers since when issues are present so that short spikes are not
/// notified, and keeps issues for the debounce time after they vanished so a
/// flapping value does not cause recovery / problem pairs.
#[derive(Default)]
pub struct Debouncer {
    seen: HashMap<i64, BTreeMap<String, Seen>>,
}

impl Debouncer {
    /// Records the current issues of a server, returns the stable ones.
    pub fn observe(&mut self, server: i64, issues: &[IssueOut], now: DateTime<Utc>, debounce: Duration) -> Vec<IssueOut> {
        let m = self.seen.entry(server).or_default();
        for i in issues {
            m.entry(issue_key(i))
                .and_modify(|s| {
                    s.last = now;
                    s.issue = i.clone();
                })
                .or_insert(Seen { first: now, last: now, issue: i.clone() });
        }
        m.retain(|_, s| s.last == now || now - s.last < debounce);
        let mut out: Vec<IssueOut> = m.values().filter(|s| now - s.first >= debounce).map(|s| s.issue.clone()).collect();
        sort_issues(&mut out);
        out
    }

    /// Drops servers that no longer exist or are disabled.
    pub fn retain_servers(&mut self, ids: &HashSet<i64>) {
        self.seen.retain(|id, _| ids.contains(id));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Problem,
    Recovery,
    Reminder,
    Test,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Problem => "problem",
            Self::Recovery => "recovery",
            Self::Reminder => "reminder",
            Self::Test => "test",
        }
    }
}

/// What to send for one channel and server, given what was reported last.
/// `None` with `current != previous` = only update the stored state (e.g.
/// some issues resolved while others remain open).
pub fn decide(
    previous: &BTreeSet<String>,
    last_sent: Option<DateTime<Utc>>,
    current: &BTreeSet<String>,
    notify_recovery: bool,
    repeat_minutes: Option<i32>,
    now: DateTime<Utc>,
) -> Option<EventKind> {
    if current.difference(previous).next().is_some() {
        return Some(EventKind::Problem);
    }
    if current.is_empty() {
        return (!previous.is_empty() && notify_recovery).then_some(EventKind::Recovery);
    }
    if current == previous {
        if let Some(m) = repeat_minutes.filter(|m| *m > 0) {
            if last_sent.is_none_or(|t| now - t >= Duration::minutes(i64::from(m))) {
                return Some(EventKind::Reminder);
            }
        }
    }
    None
}

#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub event: EventKind,
    pub server_id: Option<i64>,
    pub server: String,
    /// status color of the server
    pub status: String,
    /// highest severity of the open issues (null: recovery / test)
    pub severity: Option<IssueSeverity>,
    pub title: String,
    pub text: String,
    /// open issues at or above the channel's minimum severity
    pub issues: Vec<IssueOut>,
    pub new_issues: Vec<IssueOut>,
    pub resolved_issues: Vec<IssueOut>,
    pub at: DateTime<Utc>,
}

fn line(i: &IssueOut) -> String {
    format!("{} {}: {}", sev_str(i.severity).to_uppercase(), i.category, i.message)
}

fn more(n: usize) -> String {
    if n > 1 {
        format!(" (+{} more)", n - 1)
    } else {
        String::new()
    }
}

pub fn build_event(
    kind: EventKind,
    server_id: Option<i64>,
    server: &str,
    status: &str,
    current: &[IssueOut],
    previous: &[IssueOut],
    now: DateTime<Utc>,
) -> Event {
    let prev_keys: BTreeSet<String> = previous.iter().map(issue_key).collect();
    let cur_keys: BTreeSet<String> = current.iter().map(issue_key).collect();
    let new_issues: Vec<IssueOut> = current.iter().filter(|i| !prev_keys.contains(&issue_key(i))).cloned().collect();
    let mut resolved: Vec<IssueOut> = previous.iter().filter(|i| !cur_keys.contains(&issue_key(i))).cloned().collect();
    sort_issues(&mut resolved);
    let still: Vec<&IssueOut> = current.iter().filter(|i| prev_keys.contains(&issue_key(i))).collect();
    let severity = current.iter().map(|i| i.severity).max();
    let sev_up = severity.map(|s| sev_str(s).to_uppercase()).unwrap_or_default();

    let title = match kind {
        EventKind::Problem => match new_issues.first() {
            Some(first) => format!("{} {server}: {}{}", sev_str(first.severity).to_uppercase(), first.message, more(new_issues.len())),
            None => format!("{sev_up} {server}"),
        },
        EventKind::Recovery => match resolved.first() {
            Some(first) => format!("RESOLVED {server}: {}{}", first.message, more(resolved.len())),
            None => format!("RESOLVED {server}"),
        },
        EventKind::Reminder => format!("{sev_up} {server}: {} open issue{}", current.len(), if current.len() == 1 { "" } else { "s" }),
        EventKind::Test => "Symoi test notification".to_string(),
    };

    let mut text = String::new();
    let mut section = |head: &str, items: Vec<String>| {
        if !items.is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(head);
            text.push('\n');
            for it in items {
                text.push_str("- ");
                text.push_str(&it);
                text.push('\n');
            }
        }
    };
    if kind == EventKind::Test {
        text.push_str("This is a test message from Symoi. The channel works.\n");
    } else {
        section("New:", new_issues.iter().map(line).collect());
        section(if kind == EventKind::Reminder { "Open:" } else { "Still open:" }, still.iter().map(|i| line(i)).collect());
        section("Resolved:", resolved.iter().map(|i| format!("{}: {}", i.category, i.message)).collect());
        text.push_str(&format!("\nServer {server} is {status}.\n"));
    }

    Event {
        event: kind,
        server_id,
        server: server.to_string(),
        status: status.to_string(),
        severity: if matches!(kind, EventKind::Recovery | EventKind::Test) { None } else { severity },
        title,
        text: text.trim_start().to_string(),
        issues: current.to_vec(),
        new_issues,
        resolved_issues: resolved,
        at: now,
    }
}

// ---------------------------------------------------------------------------
// delivery
// ---------------------------------------------------------------------------

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

fn ntfy_priority(ev: &Event) -> u8 {
    match (ev.event, ev.severity) {
        (EventKind::Problem | EventKind::Reminder, Some(IssueSeverity::Critical)) => 4,
        _ => 3,
    }
}

fn ntfy_tags(ev: &Event) -> Vec<&'static str> {
    match (ev.event, ev.severity) {
        (EventKind::Recovery, _) => vec!["white_check_mark"],
        (EventKind::Test, _) => vec!["bell"],
        (_, Some(IssueSeverity::Critical)) => vec!["rotating_light"],
        _ => vec!["warning"],
    }
}

fn gotify_priority(ev: &Event) -> u8 {
    match (ev.event, ev.severity) {
        (EventKind::Problem | EventKind::Reminder, Some(IssueSeverity::Critical)) => 8,
        (EventKind::Problem | EventKind::Reminder, _) => 5,
        _ => 4,
    }
}

/// "error sending request: … : Connection refused" – reqwest hides the cause in `source()`.
fn error_chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut src = e.source();
    while let Some(c) = src {
        let m = c.to_string();
        if !out.contains(&m) {
            out.push_str(": ");
            out.push_str(&m);
        }
        src = c.source();
    }
    out
}

async fn check_response(r: reqwest::Result<reqwest::Response>) -> Result<(), String> {
    let r = r.map_err(|e| format!("request failed: {}", error_chain(&e)))?;
    let status = r.status();
    if status.is_success() {
        return Ok(());
    }
    let body = r.text().await.unwrap_or_default();
    Err(format!("HTTP {status}: {}", truncate(body.trim(), 200)))
}

/// Delivers an event through a channel.
pub async fn send(kind: ChannelKind, config: &Value, ev: &Event) -> Result<(), String> {
    let cfg_err = |e: serde_json::Error| format!("invalid channel settings: {e}");
    let http = || reqwest::Client::builder().timeout(SEND_TIMEOUT).build().map_err(|e| e.to_string());
    match kind {
        ChannelKind::Webhook => {
            let c: WebhookConfig = serde_json::from_value(config.clone()).map_err(cfg_err)?;
            let mut req = http()?.post(&c.url).json(ev);
            if let Some(a) = &c.authorization {
                req = req.header("Authorization", a);
            }
            check_response(req.send().await).await
        }
        ChannelKind::Ntfy => {
            let c: NtfyConfig = serde_json::from_value(config.clone()).map_err(cfg_err)?;
            // JSON publishing (POST to the server root): UTF-8 titles, no header encoding
            let body = json!({
                "topic": c.topic, "title": ev.title, "message": ev.text,
                "priority": ntfy_priority(ev), "tags": ntfy_tags(ev),
            });
            let mut req = http()?.post(format!("{}/", c.server.trim_end_matches('/'))).json(&body);
            if let Some(t) = &c.token {
                req = req.bearer_auth(t);
            }
            check_response(req.send().await).await
        }
        ChannelKind::Gotify => {
            let c: GotifyConfig = serde_json::from_value(config.clone()).map_err(cfg_err)?;
            let body = json!({ "title": ev.title, "message": ev.text, "priority": gotify_priority(ev) });
            let req = http()?.post(format!("{}/message", c.url.trim_end_matches('/'))).header("X-Gotify-Key", &c.token).json(&body);
            check_response(req.send().await).await
        }
        ChannelKind::Email => send_email(&serde_json::from_value(config.clone()).map_err(cfg_err)?, ev).await,
    }
}

async fn send_email(c: &EmailConfig, ev: &Event) -> Result<(), String> {
    use lettre::{
        message::{header::ContentType, Mailbox},
        transport::smtp::authentication::Credentials,
        AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    };
    let mailbox = |s: &str| s.parse::<Mailbox>().map_err(|e| format!("invalid address '{s}': {e}"));
    let mut b = Message::builder().from(mailbox(&c.from)?).subject(ev.title.clone());
    for t in &c.to {
        b = b.to(mailbox(t)?);
    }
    let msg = b.header(ContentType::TEXT_PLAIN).body(ev.text.clone()).map_err(|e| e.to_string())?;
    let (builder, default_port) = match c.security.as_str() {
        "tls" => (AsyncSmtpTransport::<Tokio1Executor>::relay(&c.host).map_err(|e| e.to_string())?, 465),
        "none" => (AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&c.host), 25),
        _ => (AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&c.host).map_err(|e| e.to_string())?, 587),
    };
    let mut builder = builder.port(c.port.unwrap_or(default_port)).timeout(Some(SEND_TIMEOUT));
    if let Some(u) = &c.username {
        builder = builder.credentials(Credentials::new(u.clone(), c.password.clone().unwrap_or_default()));
    }
    builder.build().send(msg).await.map(|_| ()).map_err(|e| format!("SMTP: {e}"))
}

async fn log_delivery(pool: &PgPool, ch: &ChannelRow, server: Option<&ServerRow>, ev: &Event, r: &Result<(), String>) {
    let res = sqlx::query(
        "INSERT INTO notification_log (channel_id, channel_name, server_id, server_name, event, title, ok, error)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(ch.id)
    .bind(&ch.name)
    .bind(server.map(|s| s.id))
    .bind(server.map(|s| s.name.as_str()))
    .bind(ev.event.as_str())
    .bind(&ev.title)
    .bind(r.is_ok())
    .bind(r.as_ref().err().map(|e| truncate(e, 500)))
    .execute(pool)
    .await;
    if let Err(e) = res {
        tracing::warn!("notification log entry not written: {e}");
    }
    if let Err(e) = r {
        tracing::warn!("notification via '{}' failed: {e}", ch.name);
    }
}

/// Sends a test message through a channel and logs it.
pub async fn send_test(pool: &PgPool, ch: &ChannelRow) -> Result<(), String> {
    let kind = ch.kind().ok_or("unknown channel kind")?;
    let ev = build_event(EventKind::Test, None, "Symoi", "green", &[], &[], Utc::now());
    let r = send(kind, &ch.config.0, &ev).await;
    log_delivery(pool, ch, None, &ev, &r).await;
    r
}

// ---------------------------------------------------------------------------
// notifier loop
// ---------------------------------------------------------------------------

pub struct Notifier {
    debouncer: Debouncer,
    started: DateTime<Utc>,
    debounce: Duration,
}

impl Notifier {
    pub fn new(now: DateTime<Utc>, debounce_secs: i64) -> Self {
        Self { debouncer: Debouncer::default(), started: now, debounce: Duration::seconds(debounce_secs) }
    }

    /// One evaluation; returns the number of delivery attempts. `local` is
    /// the local time of day for the quiet hours.
    pub async fn tick(&mut self, pool: &PgPool, now: DateTime<Utc>, local: NaiveTime) -> anyhow::Result<usize> {
        let settings = settings::load(pool).await?;
        let servers: Vec<ServerRow> = db::server_rows(pool).await?.into_iter().filter(|s| s.enabled).collect();
        let data = db::servers_status(pool, &settings, &servers).await?;
        let mut stable: HashMap<i64, (Vec<IssueOut>, String)> = HashMap::new();
        for (s, d) in servers.iter().zip(&data) {
            let issues: Vec<IssueOut> = d.evaluation.issues.iter().filter(|i| !i.muted).map(IssueOut::from).collect();
            let color = serde_json::to_value(d.evaluation.status).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
            stable.insert(s.id, (self.debouncer.observe(s.id, &issues, now, self.debounce), color));
        }
        self.debouncer.retain_servers(&servers.iter().map(|s| s.id).collect());
        // after a restart the debouncer has not seen enough yet
        if now - self.started < self.debounce {
            return Ok(0);
        }
        let channels: Vec<ChannelRow> =
            sqlx::query_as(&format!("SELECT {CHANNEL_COLS} FROM notification_channels WHERE enabled ORDER BY id")).fetch_all(pool).await?;
        if channels.is_empty() {
            return Ok(0);
        }
        type StateRow = (i64, i64, Json<Vec<IssueOut>>, Option<DateTime<Utc>>, Option<DateTime<Utc>>);
        let states: Vec<StateRow> =
            sqlx::query_as("SELECT channel_id, server_id, issues, last_sent_at, failed_at FROM notification_state").fetch_all(pool).await?;
        let states: HashMap<(i64, i64), (Vec<IssueOut>, Option<DateTime<Utc>>, Option<DateTime<Utc>>)> =
            states.into_iter().map(|(c, s, i, l, f)| ((c, s), (i.0, l, f))).collect();

        let mut attempts = 0;
        for ch in &channels {
            let Some(kind) = ch.kind() else { continue };
            if ch.quiet_at(local) {
                continue;
            }
            let min = ch.min_severity();
            for s in &servers {
                let (issues, color) = &stable[&s.id];
                let current: Vec<IssueOut> = issues.iter().filter(|i| i.severity >= min).cloned().collect();
                let (previous, last_sent, failed_at) = states.get(&(ch.id, s.id)).cloned().unwrap_or_default();
                if failed_at.is_some_and(|t| now - t < Duration::seconds(RETRY_AFTER_SECS)) {
                    continue;
                }
                let prev_keys: BTreeSet<String> = previous.iter().map(issue_key).collect();
                let cur_keys: BTreeSet<String> = current.iter().map(issue_key).collect();
                match decide(&prev_keys, last_sent, &cur_keys, ch.notify_recovery, ch.repeat_minutes, now) {
                    Some(ev_kind) => {
                        let ev = build_event(ev_kind, Some(s.id), &s.name, color, &current, &previous, now);
                        let r = send(kind, &ch.config.0, &ev).await;
                        attempts += 1;
                        log_delivery(pool, ch, Some(s), &ev, &r).await;
                        if r.is_ok() {
                            save_state(pool, ch.id, s.id, &current, Some(now), None).await?;
                        } else {
                            save_state(pool, ch.id, s.id, &previous, last_sent, Some(now)).await?;
                        }
                    }
                    None if cur_keys != prev_keys || failed_at.is_some() => {
                        save_state(pool, ch.id, s.id, &current, last_sent, None).await?;
                    }
                    None => {}
                }
            }
        }
        Ok(attempts)
    }
}

async fn save_state(
    pool: &PgPool,
    channel: i64,
    server: i64,
    issues: &[IssueOut],
    last_sent: Option<DateTime<Utc>>,
    failed_at: Option<DateTime<Utc>>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO notification_state (channel_id, server_id, issues, last_sent_at, failed_at) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (channel_id, server_id) DO UPDATE SET issues = $3, last_sent_at = $4, failed_at = $5",
    )
    .bind(channel)
    .bind(server)
    .bind(Json(issues))
    .bind(last_sent)
    .bind(failed_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub fn start(pool: PgPool) {
    tokio::spawn(async move {
        let mut n = Notifier::new(Utc::now(), DEBOUNCE_SECS);
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            if let Err(e) = n.tick(&pool, Utc::now(), Local::now().time()).await {
                tracing::error!("notifier tick failed: {e:#}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn issue(sev: IssueSeverity, cat: &str, subject: Option<&str>, msg: &str) -> IssueOut {
        IssueOut { severity: sev, category: cat.into(), subject: subject.map(Into::into), message: msg.into() }
    }
    fn t(s: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000 + s, 0).unwrap()
    }
    fn hm(s: &str) -> NaiveTime {
        parse_hhmm(s).unwrap()
    }
    fn keys(v: &[&str]) -> BTreeSet<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    use IssueSeverity::{Critical, Warning};

    #[test]
    fn quiet_hours() {
        assert!(in_quiet_hours(hm("22:00"), hm("07:00"), hm("23:30")));
        assert!(in_quiet_hours(hm("22:00"), hm("07:00"), hm("06:59")));
        assert!(!in_quiet_hours(hm("22:00"), hm("07:00"), hm("07:00")));
        assert!(!in_quiet_hours(hm("22:00"), hm("07:00"), hm("12:00")));
        assert!(in_quiet_hours(hm("12:00"), hm("13:00"), hm("12:30")));
        assert!(!in_quiet_hours(hm("12:00"), hm("13:00"), hm("13:30")));
        assert!(!in_quiet_hours(hm("08:00"), hm("08:00"), hm("08:00")), "equal times = none");
        assert!(parse_hhmm("25:00").is_none() && parse_hhmm("noon").is_none());
        assert_eq!(hm("7:05").format("%H:%M").to_string(), "07:05");
    }

    #[test]
    fn issue_keys_ignore_the_message_but_not_the_severity() {
        let a = issue(Warning, "disk", Some("/"), "Disk / is 81% full");
        let b = issue(Warning, "disk", Some("/"), "Disk / is 83% full");
        let c = issue(Critical, "disk", Some("/"), "Disk / is 95% full");
        assert_eq!(issue_key(&a), issue_key(&b));
        assert_ne!(issue_key(&a), issue_key(&c));
        assert_eq!(issue_key(&issue(Critical, "contact", None, "x")), "contact||critical");
    }

    #[test]
    fn debouncer_needs_stable_issues() {
        let d = Duration::seconds(60);
        let mut db = Debouncer::default();
        let a = issue(Warning, "cpu", None, "load");
        assert!(db.observe(1, std::slice::from_ref(&a), t(0), d).is_empty(), "new: not yet");
        assert!(db.observe(1, std::slice::from_ref(&a), t(30), d).is_empty());
        assert_eq!(db.observe(1, std::slice::from_ref(&a), t(60), d), vec![a.clone()], "present for 60 s");
        // gone briefly: still reported, no recovery for a short dip
        assert_eq!(db.observe(1, &[], t(90), d), vec![a.clone()]);
        assert_eq!(db.observe(1, std::slice::from_ref(&a), t(100), d), vec![a.clone()], "back: still stable, first seen kept");
        assert_eq!(db.observe(1, &[], t(130), d), vec![a.clone()]);
        assert!(db.observe(1, &[], t(160), d).is_empty(), "absent for 60 s");
        // a short spike is never reported
        assert!(db.observe(1, std::slice::from_ref(&a), t(200), d).is_empty());
        assert!(db.observe(1, &[], t(230), d).is_empty());
        assert!(db.observe(1, &[], t(300), d).is_empty());
        // the latest message is kept; servers are independent; zero debounce = immediate
        let mut z = Debouncer::default();
        let b = issue(Critical, "contact", None, "unreachable");
        assert_eq!(z.observe(2, std::slice::from_ref(&b), t(0), Duration::zero()), vec![b.clone()]);
        assert!(z.observe(2, &[], t(1), Duration::zero()).is_empty());
        assert!(z.observe(3, &[], t(1), Duration::zero()).is_empty());
        z.retain_servers(&HashSet::from([3]));
        assert!(!z.seen.contains_key(&2));
    }

    #[test]
    fn debouncer_sorts_critical_first() {
        let mut db = Debouncer::default();
        let v = [issue(Warning, "a", None, "w"), issue(Critical, "z", None, "c")];
        let out = db.observe(1, &v, t(0), Duration::zero());
        assert_eq!(out[0].severity, Critical);
    }

    #[test]
    fn decisions() {
        let none = keys(&[]);
        let a = keys(&["cpu||warning"]);
        let ab = keys(&["cpu||warning", "disk|/|critical"]);
        let b = keys(&["disk|/|critical"]);
        assert_eq!(decide(&none, None, &none, true, None, t(0)), None);
        assert_eq!(decide(&none, None, &a, true, None, t(0)), Some(EventKind::Problem));
        assert_eq!(decide(&a, Some(t(0)), &ab, true, None, t(10)), Some(EventKind::Problem), "another issue");
        assert_eq!(decide(&ab, Some(t(0)), &b, true, None, t(10)), None, "partly resolved: silent state update");
        assert_eq!(decide(&b, Some(t(0)), &none, true, None, t(10)), Some(EventKind::Recovery));
        assert_eq!(decide(&b, Some(t(0)), &none, false, None, t(10)), None, "recovery disabled");
        // reminders
        assert_eq!(decide(&a, Some(t(0)), &a, true, None, t(100_000)), None, "no repeat");
        assert_eq!(decide(&a, Some(t(0)), &a, true, Some(60), t(3599)), None);
        assert_eq!(decide(&a, Some(t(0)), &a, true, Some(60), t(3600)), Some(EventKind::Reminder));
        assert_eq!(decide(&a, None, &a, true, Some(60), t(0)), Some(EventKind::Reminder), "never sent");
        // warning → critical (other key) is a new problem
        assert_eq!(decide(&a, Some(t(0)), &keys(&["cpu||critical"]), true, None, t(1)), Some(EventKind::Problem));
    }

    #[test]
    fn event_texts() {
        let disk = issue(Critical, "disk", Some("/"), "Disk / is 95% full");
        let cpu = issue(Warning, "cpu", None, "Load 3.0 per core");
        let mem = issue(Warning, "memory", None, "Memory 90% used");
        let ev = build_event(EventKind::Problem, Some(7), "web01", "red", &[disk.clone(), cpu.clone()], &[cpu.clone()], t(0));
        assert_eq!(ev.title, "CRITICAL web01: Disk / is 95% full");
        assert_eq!(ev.severity, Some(Critical));
        assert_eq!(ev.new_issues, vec![disk.clone()]);
        assert!(ev.text.starts_with("New:\n- CRITICAL disk: Disk / is 95% full\n"), "{}", ev.text);
        assert!(ev.text.contains("Still open:\n- WARNING cpu: Load 3.0 per core"));
        assert!(ev.text.ends_with("Server web01 is red.\n"));

        let ev = build_event(EventKind::Problem, Some(7), "web01", "yellow", &[cpu.clone(), mem.clone()], &[], t(0));
        assert_eq!(ev.title, "WARNING web01: Load 3.0 per core (+1 more)");

        let ev = build_event(EventKind::Recovery, Some(7), "web01", "green", &[], &[disk.clone(), cpu.clone()], t(0));
        assert_eq!(ev.title, "RESOLVED web01: Disk / is 95% full (+1 more)");
        assert_eq!(ev.severity, None);
        assert_eq!(ev.resolved_issues.len(), 2);
        assert!(ev.text.starts_with("Resolved:\n- disk: Disk / is 95% full\n"), "{}", ev.text);

        let ev = build_event(EventKind::Reminder, Some(7), "web01", "yellow", std::slice::from_ref(&cpu), std::slice::from_ref(&cpu), t(0));
        assert_eq!(ev.title, "WARNING web01: 1 open issue");
        assert!(ev.text.starts_with("Open:\n- WARNING cpu"), "{}", ev.text);

        let ev = build_event(EventKind::Test, None, "Symoi", "green", &[], &[], t(0));
        assert_eq!(ev.title, "Symoi test notification");
        assert!(ev.text.contains("test message"));
        let j = serde_json::to_value(&ev).unwrap();
        assert_eq!(j["event"], "test");
    }

    #[test]
    fn config_validation() {
        let v = |k, j: Value| validate_config(k, &j);
        // webhook
        assert_eq!(v(ChannelKind::Webhook, json!({"url": " https://hooks.example/x/ "})).unwrap(), json!({"url": "https://hooks.example/x"}));
        assert!(v(ChannelKind::Webhook, json!({"url": "ftp://x"})).is_err());
        assert!(v(ChannelKind::Webhook, json!({"url": "file:///etc/passwd"})).is_err());
        assert!(v(ChannelKind::Webhook, json!({"url": "https://x", "evil": 1})).is_err(), "unknown fields");
        assert!(v(ChannelKind::Webhook, json!({"url": "https://x", "authorization": "Bearer a\r\nX-Injected: 1"})).is_err());
        assert_eq!(v(ChannelKind::Webhook, json!({"url": "https://x", "authorization": ""})).unwrap(), json!({"url": "https://x"}));
        // ntfy
        assert_eq!(v(ChannelKind::Ntfy, json!({"topic": "symoi-alerts"})).unwrap(), json!({"server": "https://ntfy.sh", "topic": "symoi-alerts"}));
        assert!(v(ChannelKind::Ntfy, json!({"topic": "a/b"})).is_err());
        assert!(v(ChannelKind::Ntfy, json!({"topic": ""})).is_err());
        assert_eq!(v(ChannelKind::Ntfy, json!({"server": "", "topic": "t"})).unwrap()["server"], "https://ntfy.sh");
        // gotify
        assert!(v(ChannelKind::Gotify, json!({"url": "https://gotify.example"})).is_err(), "token required");
        assert!(v(ChannelKind::Gotify, json!({"url": "https://gotify.example", "token": " "})).is_err());
        assert!(v(ChannelKind::Gotify, json!({"url": "https://gotify.example", "token": "A1"})).is_ok());
        // email
        let ok = json!({"host": "smtp.example", "from": "Symoi <symoi@example.org>", "to": ["ops@example.org", " "]});
        let e = v(ChannelKind::Email, ok.clone()).unwrap();
        assert_eq!(e["security"], "starttls");
        assert_eq!(e["to"], json!(["ops@example.org"]));
        assert!(e.get("port").is_none());
        assert!(v(ChannelKind::Email, json!({"host": "smtp.example", "from": "x", "to": ["ops@example.org"]})).is_err(), "from");
        assert!(v(ChannelKind::Email, json!({"host": "smtp.example", "from": "a@b.c", "to": []})).is_err(), "to");
        assert!(v(ChannelKind::Email, json!({"host": "smtp.example", "from": "a@b.c", "to": ["no-at"]})).is_err());
        assert!(v(ChannelKind::Email, json!({"host": "", "from": "a@b.c", "to": ["d@e.f"]})).is_err());
        assert!(v(ChannelKind::Email, json!({"host": "smtp.example", "security": "ssl", "from": "a@b.c", "to": ["d@e.f"]})).is_err());
        assert!(v(ChannelKind::Email, json!({"host": "smtp.example", "port": 0, "from": "a@b.c", "to": ["d@e.f"]})).is_err());
        assert!(v(ChannelKind::Email, json!({"host": "smtp.example", "port": 70000, "from": "a@b.c", "to": ["d@e.f"]})).is_err());
        assert!(v(ChannelKind::Email, json!({"host": "smtp.example", "from": "a@b.c\r\nBcc: x@y.z", "to": ["d@e.f"]})).is_err(), "header injection");
        assert!(v(ChannelKind::Email, json!({"host": "smtp.example", "from": "a@b.c", "to": ["d@e.f\nBcc: x@y.z"]})).is_err());
        assert!(v(ChannelKind::Webhook, json!("not an object")).is_err());
    }

    #[test]
    fn secrets_are_kept_hidden_and_merged() {
        let old = json!({"url": "https://g", "token": "s3cret"});
        let mut new = json!({"url": "https://g2"});
        merge_secrets(ChannelKind::Gotify, &mut new, Some(&old));
        assert_eq!(new["token"], "s3cret", "left out = keep");
        let mut new = json!({"url": "https://g2", "token": null});
        merge_secrets(ChannelKind::Gotify, &mut new, Some(&old));
        assert_eq!(new["token"], "s3cret", "null = keep");
        let mut new = json!({"url": "https://g2", "token": "n3w"});
        merge_secrets(ChannelKind::Gotify, &mut new, Some(&old));
        assert_eq!(new["token"], "n3w");
        let mut new = json!({"url": "https://hook", "authorization": ""});
        merge_secrets(ChannelKind::Webhook, &mut new, Some(&json!({"url": "x", "authorization": "Bearer a"})));
        assert!(new.get("authorization").is_none(), "empty = remove");
        let mut new = json!({"url": "https://hook", "authorization": null});
        merge_secrets(ChannelKind::Webhook, &mut new, None);
        assert!(new.get("authorization").is_none());

        let (p, set) = public_config(ChannelKind::Email, &json!({"host": "h", "username": "u", "password": "pw"}));
        assert_eq!(p, json!({"host": "h", "username": "u"}));
        assert_eq!(set, ["password"]);
        let (_, set) = public_config(ChannelKind::Ntfy, &json!({"topic": "t"}));
        assert!(set.is_empty());
    }

    // ---- delivery against local fake servers ----

    type Captured = Arc<Mutex<Vec<(String, axum::http::HeaderMap, Value)>>>;

    /// HTTP server that records every request (path, headers, JSON body) and
    /// answers with `status`.
    async fn fake_http(status: u16) -> (String, Captured) {
        let seen: Captured = Arc::default();
        let s2 = seen.clone();
        let app = axum::Router::new().fallback(move |uri: axum::http::Uri, headers: axum::http::HeaderMap, body: String| {
            let s2 = s2.clone();
            async move {
                s2.lock().unwrap().push((uri.path().to_string(), headers, serde_json::from_str(&body).unwrap_or(Value::Null)));
                (axum::http::StatusCode::from_u16(status).unwrap(), "fake says no")
            }
        });
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    fn sample_event() -> Event {
        let disk = issue(Critical, "disk", Some("/"), "Disk / is 95% full");
        build_event(EventKind::Problem, Some(3), "web01", "red", std::slice::from_ref(&disk), &[], t(0))
    }

    #[tokio::test]
    async fn webhook_delivery() {
        let (url, seen) = fake_http(200).await;
        let cfg = json!({"url": format!("{url}/hook"), "authorization": "Bearer abc"});
        send(ChannelKind::Webhook, &cfg, &sample_event()).await.unwrap();
        let (path, headers, body) = seen.lock().unwrap()[0].clone();
        assert_eq!(path, "/hook");
        assert_eq!(headers["authorization"], "Bearer abc");
        assert_eq!(body["event"], "problem");
        assert_eq!(body["server"], "web01");
        assert_eq!(body["severity"], "critical");
        assert_eq!(body["new_issues"][0]["subject"], "/");
        assert_eq!(body["title"], "CRITICAL web01: Disk / is 95% full");

        let (url, _) = fake_http(500).await;
        let e = send(ChannelKind::Webhook, &json!({"url": url}), &sample_event()).await.unwrap_err();
        assert!(e.contains("HTTP 500") && e.contains("fake says no"), "{e}");
        let e = send(ChannelKind::Webhook, &json!({"url": "http://127.0.0.1:1"}), &sample_event()).await.unwrap_err();
        assert!(e.contains("request failed") && e.to_lowercase().contains("connection refused"), "the cause is shown: {e}");
    }

    #[tokio::test]
    async fn ntfy_and_gotify_delivery() {
        let (url, seen) = fake_http(200).await;
        send(ChannelKind::Ntfy, &json!({"server": url, "topic": "alerts", "token": "tk"}), &sample_event()).await.unwrap();
        let (path, headers, body) = seen.lock().unwrap()[0].clone();
        assert_eq!(path, "/");
        assert_eq!(headers["authorization"], "Bearer tk");
        assert_eq!(body["topic"], "alerts");
        assert_eq!(body["priority"], 4);
        assert_eq!(body["tags"], json!(["rotating_light"]));
        assert!(body["message"].as_str().unwrap().contains("Disk / is 95% full"));

        let (url, seen) = fake_http(200).await;
        send(ChannelKind::Gotify, &json!({"url": format!("{url}/gotify/"), "token": "AppTok"}), &sample_event()).await.unwrap();
        let (path, headers, body) = seen.lock().unwrap()[0].clone();
        assert_eq!(path, "/gotify/message");
        assert_eq!(headers["x-gotify-key"], "AppTok");
        assert_eq!(body["priority"], 8);
        assert_eq!(body["title"], "CRITICAL web01: Disk / is 95% full");
    }

    #[test]
    fn priorities_follow_the_event() {
        let mut ev = sample_event();
        assert_eq!((ntfy_priority(&ev), gotify_priority(&ev)), (4, 8));
        ev.severity = Some(Warning);
        assert_eq!((ntfy_priority(&ev), gotify_priority(&ev), ntfy_tags(&ev)), (3, 5, vec!["warning"]));
        ev.event = EventKind::Recovery;
        ev.severity = None;
        assert_eq!((ntfy_priority(&ev), gotify_priority(&ev), ntfy_tags(&ev)), (3, 4, vec!["white_check_mark"]));
    }

    /// Minimal SMTP server (no TLS, no auth): records the commands and the message.
    async fn fake_smtp() -> (u16, Arc<Mutex<Vec<String>>>) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let s2 = seen.clone();
        tokio::spawn(async move {
            let (sock, _) = l.accept().await.unwrap();
            let (r, mut w) = sock.into_split();
            let mut r = BufReader::new(r);
            w.write_all(b"220 fake ESMTP\r\n").await.unwrap();
            let mut in_data = false;
            let mut line = String::new();
            loop {
                line.clear();
                if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                    break;
                }
                s2.lock().unwrap().push(line.trim_end().to_string());
                if in_data {
                    if line == ".\r\n" {
                        in_data = false;
                        w.write_all(b"250 queued\r\n").await.unwrap();
                    }
                    continue;
                }
                let cmd = line.to_ascii_uppercase();
                let reply: &[u8] = if cmd.starts_with("EHLO") {
                    b"250-fake\r\n250 8BITMIME\r\n"
                } else if cmd.starts_with("DATA") {
                    in_data = true;
                    b"354 go ahead\r\n"
                } else if cmd.starts_with("QUIT") {
                    w.write_all(b"221 bye\r\n").await.unwrap();
                    break;
                } else {
                    b"250 ok\r\n"
                };
                w.write_all(reply).await.unwrap();
            }
        });
        (port, seen)
    }

    #[tokio::test]
    async fn email_delivery() {
        let (port, seen) = fake_smtp().await;
        let cfg = json!({"host": "127.0.0.1", "port": port, "security": "none",
                         "from": "Symoi <symoi@example.org>", "to": ["ops@example.org", "oncall@example.org"]});
        let cfg = validate_config(ChannelKind::Email, &cfg).unwrap();
        send(ChannelKind::Email, &cfg, &sample_event()).await.unwrap();
        let lines = seen.lock().unwrap().join("\n");
        assert!(lines.contains("MAIL FROM:<symoi@example.org>"), "{lines}");
        assert!(lines.contains("RCPT TO:<ops@example.org>") && lines.contains("RCPT TO:<oncall@example.org>"));
        assert!(lines.contains("Subject: CRITICAL web01: Disk / is 95% full"), "{lines}");
        assert!(lines.contains("Disk / is 95% full"));

        // unreachable server: a clear error
        let cfg = json!({"host": "127.0.0.1", "port": 1, "security": "none", "from": "a@b.c", "to": ["d@e.f"]});
        let e = send(ChannelKind::Email, &cfg, &sample_event()).await.unwrap_err();
        assert!(e.starts_with("SMTP:"), "{e}");
    }
}
