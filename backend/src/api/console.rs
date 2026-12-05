//! Browser console: an `ssh` / `mosh` session in a pty, bridged to a
//! WebSocket (see docs/API.md and `crate::console`).
//!
//! Binary frames carry terminal data in both directions; text frames carry
//! JSON control messages (client: resize / input, server: exit / error).

use super::CurrentUser;
use crate::{
    console::{self, Control, Mode, PtyProcess, SessionSlot},
    db,
    error::{AppError, AppResult},
    models::ServerRow,
    AppState,
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Extension, Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Instant;

async fn load_server(st: &AppState, id: i64) -> AppResult<ServerRow> {
    db::server_row(&st.pool, id).await?.ok_or_else(|| AppError::NotFound("server not found".into()))
}

#[derive(Serialize)]
pub struct ConsoleInfo {
    pub server_id: i64,
    pub name: String,
    pub target: String,
    /// mosh is installed on the Symoi host
    pub mosh_local: bool,
    /// mosh is installed on the server (latest package inventory; null = unknown)
    pub mosh_remote: Option<bool>,
    /// the server is configured with sudo (become)
    pub use_become: bool,
    pub idle_timeout_secs: u64,
    /// a switch: plain ssh only (no mosh, no root shell)
    pub switch: bool,
}

/// Why this device cannot get a console session in this mode (None = it can).
pub fn console_refusal(s: &ServerRow, mode: Mode, root: bool) -> Option<&'static str> {
    if s.device_type != "switch" {
        return None;
    }
    if s.username.is_empty() {
        return Some("this switch has no SSH access (set a user in the device dialog)");
    }
    if mode == Mode::Mosh || root {
        return Some("switches only offer a plain ssh console");
    }
    None
}

pub async fn info(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<ConsoleInfo>> {
    let s = load_server(&st, id).await?;
    if s.device_type == "switch" && s.username.is_empty() {
        return Err(AppError::BadRequest("this switch has no SSH access (set a user in the device dialog)".into()));
    }
    let mosh_remote: Option<bool> = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM jsonb_array_elements(COALESCE(data->'packages', '[]'::jsonb)) p WHERE p->>'name' = 'mosh')
         FROM results WHERE server_id = $1 AND kind = 'packages' ORDER BY collected_at DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&st.pool)
    .await?;
    Ok(Json(ConsoleInfo {
        server_id: s.id,
        target: format!("{}@{}:{}", s.username, s.hostname, s.port),
        name: s.name,
        mosh_local: console::mosh_installed(),
        mosh_remote,
        use_become: s.use_become,
        idle_timeout_secs: console::IDLE_TIMEOUT.as_secs(),
        switch: s.device_type == "switch",
    }))
}

#[derive(Deserialize)]
pub struct WsQuery {
    mode: Option<String>,
    root: Option<bool>,
    cols: Option<u16>,
    rows: Option<u16>,
}

fn forbidden(msg: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": msg }))).into_response()
}

pub async fn ws(
    State(st): State<AppState>,
    Extension(u): Extension<CurrentUser>,
    Path(id): Path<i64>,
    Query(q): Query<WsQuery>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> AppResult<Response> {
    let h = |n: &str| headers.get(n).and_then(|v| v.to_str().ok());
    if !console::origin_allowed(h("origin"), h("host"), h("x-forwarded-host")) {
        return Ok(forbidden("cross-origin console request"));
    }
    let mode = Mode::parse(q.mode.as_deref().unwrap_or("ssh")).ok_or_else(|| AppError::BadRequest("mode must be ssh or mosh".into()))?;
    if mode == Mode::Mosh && !console::mosh_installed() {
        return Err(AppError::BadRequest("mosh is not installed on the Symoi host".into()));
    }
    let root = q.root.unwrap_or(false);
    let (cols, rows) = (q.cols.unwrap_or(80).clamp(10, 1000), q.rows.unwrap_or(24).clamp(5, 1000));
    let s = load_server(&st, id).await?;
    if let Some(why) = console_refusal(&s, mode, root) {
        return Err(AppError::BadRequest(why.into()));
    }
    let target = db::target_for(&st.pool, &s).await?;
    let key = match target.private_key.as_deref().filter(|k| !k.is_empty()) {
        Some(k) => Some(console::write_key(k).map_err(anyhow::Error::from)?),
        None => None,
    };
    let cmd = console::build_command(&target, mode, root, key.as_ref().map(|k| k.path.as_path()), st.config.host_key_checking)
        .map_err(AppError::BadRequest)?;
    let slot = SessionSlot::acquire().ok_or_else(|| AppError::Conflict("too many open console sessions".into()))?;
    let pool = st.pool.clone();
    Ok(upgrade.on_upgrade(move |socket| async move {
        let detail = format!("{} ({}) via {}{}", s.name, s.hostname, mode.as_str(), if root { " as root" } else { "" });
        crate::auth::audit(&pool, Some(&u.username), u.ip.as_deref(), "console_opened", &detail).await;
        let started = Instant::now();
        let end = bridge(socket, &cmd, cols, rows).await;
        let _key = key; // the key file lives as long as the session
        drop(slot);
        let secs = started.elapsed().as_secs();
        crate::auth::audit(&pool, Some(&u.username), u.ip.as_deref(), "console_closed", &format!("{detail}: {end} after {secs} s")).await;
    }))
}

/// Runs the session until the process exits, the browser disconnects or the
/// session is idle; returns why it ended.
async fn bridge(mut socket: WebSocket, cmd: &console::ConsoleCommand, cols: u16, rows: u16) -> String {
    let mut proc_ = match PtyProcess::spawn(cmd, cols, rows) {
        Ok(p) => p,
        Err(e) => {
            let msg = if e.kind() == std::io::ErrorKind::NotFound { format!("{} is not installed on the Symoi host", cmd.program) } else { format!("could not start {}: {e}", cmd.program) };
            let _ = socket.send(Message::Text(json!({ "type": "error", "message": msg }).to_string().into())).await;
            let _ = socket.send(Message::Close(None)).await;
            return msg;
        }
    };
    let (mut out, input) = match proc_.io() {
        Ok(io) => io,
        Err(e) => {
            proc_.terminate().await;
            return format!("pty error: {e}");
        }
    };
    let idle = tokio::time::sleep(console::IDLE_TIMEOUT);
    tokio::pin!(idle);
    let reason = loop {
        tokio::select! {
            chunk = out.recv() => match chunk {
                Some(b) => {
                    if socket.send(Message::Binary(b.into())).await.is_err() {
                        break "browser disconnected".to_string();
                    }
                }
                None => break "session ended".to_string(),
            },
            msg = socket.recv() => {
                let data = match msg {
                    Some(Ok(Message::Binary(b))) => Some(b.to_vec()),
                    Some(Ok(Message::Text(t))) => match console::parse_control(&t) {
                        Some(Control::Resize { cols, rows }) => { proc_.resize(cols, rows); None }
                        Some(Control::Input { data }) => Some(data.into_bytes()),
                        None => None,
                    },
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break "browser disconnected".to_string(),
                    Some(Ok(_)) => None,
                };
                if let Some(d) = data {
                    idle.as_mut().reset(tokio::time::Instant::now() + console::IDLE_TIMEOUT);
                    if input.send(d).await.is_err() {
                        break "session ended".to_string();
                    }
                }
            }
            () = &mut idle => {
                let _ = socket.send(Message::Text(json!({ "type": "error", "message": "closed after the idle timeout" }).to_string().into())).await;
                break "idle timeout".to_string();
            }
        }
    };
    let code = match tokio::time::timeout(std::time::Duration::from_millis(500), proc_.child.wait()).await {
        Ok(Ok(st)) => st.code(),
        _ => {
            proc_.terminate().await;
            None
        }
    };
    if reason == "session ended" {
        let _ = socket.send(Message::Text(json!({ "type": "exit", "code": code }).to_string().into())).await;
        let _ = socket.send(Message::Close(None)).await;
    }
    match code {
        Some(c) if reason == "session ended" => format!("{reason} (exit code {c})"),
        _ => reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(device_type: &str, username: &str) -> ServerRow {
        ServerRow {
            id: 1,
            name: "sw".into(),
            hostname: "192.0.2.1".into(),
            port: 22,
            username: username.into(),
            auth_method: "password".into(),
            password: Some("pw".into()),
            ssh_key_id: None,
            use_become: false,
            enabled: true,
            description: String::new(),
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            group_ids: vec![],
            capabilities: None,
            device_type: device_type.into(),
            platform: String::new(),
            snmp: None,
        }
    }

    #[test]
    fn switches_get_plain_ssh_only() {
        assert_eq!(console_refusal(&row("server", "root"), Mode::Mosh, true), None);
        assert_eq!(console_refusal(&row("switch", "admin"), Mode::Ssh, false), None);
        assert!(console_refusal(&row("switch", ""), Mode::Ssh, false).unwrap().contains("no SSH access"));
        assert!(console_refusal(&row("switch", "admin"), Mode::Mosh, false).unwrap().contains("plain ssh"));
        assert!(console_refusal(&row("switch", "admin"), Mode::Ssh, true).unwrap().contains("plain ssh"));
    }
}
