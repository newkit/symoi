//! Network Analysis: live packet capture on one or more servers (see docs/API.md).
//!
//! Runs tshark (Wireshark) or tcpdump on the monitored server over SSH and
//! streams the output to the browser via server-sent events.

use super::ApiJson;
use crate::{
    capture::{self, ProbeResult, StartConfig},
    db,
    error::{AppError, AppResult},
    models::{NetAnalysisPrefs, NetPrefsInput, NetStartBody, NetStopBody, ServerRow},
    AppState,
};
use axum::{
    extract::{Path, State},
    response::sse::{Event, KeepAlive, Sse},
    Json,
};
use serde_json::{json, Value};
use std::convert::Infallible;
use tokio_stream::{wrappers::BroadcastStream, StreamExt};

const MAX_START_SERVERS: usize = 16;

async fn load_server(st: &AppState, id: i64) -> AppResult<ServerRow> {
    db::server_row(&st.pool, id).await?.ok_or_else(|| AppError::NotFound("server not found".into()))
}

// ---------------------------------------------------------------------------
// Stored per-server settings
// ---------------------------------------------------------------------------

pub async fn prefs(State(st): State<AppState>) -> AppResult<Json<Vec<NetAnalysisPrefs>>> {
    let rows: Vec<NetAnalysisPrefs> =
        sqlx::query_as("SELECT server_id, filter, interface, tool, updated_at FROM net_analysis_prefs ORDER BY server_id")
            .fetch_all(&st.pool)
            .await?;
    Ok(Json(rows))
}

pub async fn put_prefs(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    ApiJson(input): ApiJson<NetPrefsInput>,
) -> AppResult<Json<NetAnalysisPrefs>> {
    load_server(&st, id).await?;
    let (filter, interface, tool) = merged_prefs(&st, id, input.filter, input.interface, input.tool).await?;
    upsert_prefs(&st, id, &filter, &interface, &tool).await
}

/// Stored settings with the given overrides applied (defaults: empty filter
/// and interface, tool "auto"). Everything is validated.
async fn merged_prefs(
    st: &AppState,
    id: i64,
    filter: Option<String>,
    interface: Option<String>,
    tool: Option<String>,
) -> AppResult<(String, String, String)> {
    let stored: Option<(String, String, String)> =
        sqlx::query_as("SELECT filter, interface, tool FROM net_analysis_prefs WHERE server_id = $1")
            .bind(id)
            .fetch_optional(&st.pool)
            .await?;
    let (stored_filter, stored_interface, stored_tool) =
        stored.unwrap_or_else(|| (String::new(), String::new(), "auto".into()));
    let filter = filter.unwrap_or(stored_filter);
    let interface = interface.unwrap_or(stored_interface);
    let tool = tool.unwrap_or(stored_tool);
    capture::validate_filter(&filter).map_err(AppError::BadRequest)?;
    capture::validate_interface(&interface).map_err(AppError::BadRequest)?;
    capture::validate_tool(&tool).map_err(AppError::BadRequest)?;
    Ok((filter, interface, tool))
}

async fn upsert_prefs(st: &AppState, id: i64, filter: &str, interface: &str, tool: &str) -> AppResult<Json<NetAnalysisPrefs>> {
    let row: NetAnalysisPrefs = sqlx::query_as(
        "INSERT INTO net_analysis_prefs (server_id, filter, interface, tool, updated_at)
         VALUES ($1, $2, $3, $4, now())
         ON CONFLICT (server_id) DO UPDATE
            SET filter = EXCLUDED.filter, interface = EXCLUDED.interface,
                tool = EXCLUDED.tool, updated_at = now()
         RETURNING server_id, filter, interface, tool, updated_at",
    )
    .bind(id)
    .bind(filter)
    .bind(interface)
    .bind(tool)
    .fetch_one(&st.pool)
    .await?;
    Ok(Json(row))
}

// ---------------------------------------------------------------------------
// Probe (interfaces + tools)
// ---------------------------------------------------------------------------

pub async fn probe(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<ProbeResult>> {
    let row = load_server(&st, id).await?;
    let target = db::target_for(&st.pool, &row).await.map_err(AppError::Other)?;
    Ok(Json(capture::probe(&target, st.config.host_key_checking).await))
}

// ---------------------------------------------------------------------------
// Start / stop / state
// ---------------------------------------------------------------------------

pub async fn start(State(st): State<AppState>, ApiJson(body): ApiJson<NetStartBody>) -> AppResult<Json<Value>> {
    if body.servers.is_empty() {
        return Err(AppError::BadRequest("no servers given".into()));
    }
    if body.servers.len() > MAX_START_SERVERS {
        return Err(AppError::BadRequest(format!("at most {MAX_START_SERVERS} servers at a time")));
    }
    // validate the given values upfront (stored ones were validated on save)
    for item in &body.servers {
        if let Some(f) = &item.filter {
            capture::validate_filter(f).map_err(AppError::BadRequest)?;
        }
        if let Some(i) = &item.interface {
            capture::validate_interface(i).map_err(AppError::BadRequest)?;
        }
        if let Some(t) = &item.tool {
            capture::validate_tool(t).map_err(AppError::BadRequest)?;
        }
    }
    let mut started = Vec::new();
    let mut errors = Vec::new();
    for item in body.servers {
        match start_one(&st, &item).await {
            Ok(info) => started.push(json!({
                "server_id": info.server_id, "server_name": info.server_name, "tool": info.tool,
            })),
            Err(e) => errors.push(json!({ "server_id": item.server_id, "error": e })),
        }
    }
    Ok(Json(json!({ "started": started, "errors": errors })))
}

async fn start_one(st: &AppState, item: &crate::models::NetStartItem) -> Result<capture::CaptureInfo, String> {
    let row = db::server_row(&st.pool, item.server_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "server not found".to_string())?;
    let (filter, interface, tool) =
        merged_prefs(st, item.server_id, item.filter.clone(), item.interface.clone(), item.tool.clone())
            .await
            .map_err(|e| e.to_string())?;
    if interface.is_empty() {
        return Err("no interface selected".into());
    }
    let _ = upsert_prefs(st, item.server_id, &filter, &interface, &tool)
        .await
        .map_err(|e| format!("could not save the settings: {e}"))?;
    let target = db::target_for(&st.pool, &row).await.map_err(|e| e.to_string())?;
    st.net
        .start(StartConfig {
            server_id: row.id,
            server_name: row.name,
            target,
            tool,
            interface,
            filter,
            host_key_checking: st.config.host_key_checking,
        })
        .await
}

pub async fn stop(State(st): State<AppState>, ApiJson(body): ApiJson<NetStopBody>) -> Json<Value> {
    let stopped = st.net.stop(&body.server_ids);
    Json(json!({ "stopped": stopped }))
}

pub async fn state(State(st): State<AppState>) -> Json<Vec<capture::CaptureInfo>> {
    Json(st.net.list())
}

// ---------------------------------------------------------------------------
// Live stream (SSE)
// ---------------------------------------------------------------------------

fn sse_event(ev: &capture::CaptureEvent) -> Result<Event, Infallible> {
    Ok(Event::default()
        .json_data(ev)
        .unwrap_or_else(|_| Event::default().data(r#"{"type":"status","state":"error","detail":"serialize error"}"#)))
}

/// Status events are never replayed through the history, so they are always
/// forwarded; line events only when newer than the replayed history.
fn forward_live(ev: &capture::CaptureEvent, upto: u64) -> bool {
    match ev {
        capture::CaptureEvent::Status { .. } => true,
        capture::CaptureEvent::Line { seq, .. } => *seq > upto,
    }
}

/// Live capture events: the history of all running captures first (so a
/// page load / reconnect shows what has been captured), then everything new.
pub async fn stream(State(st): State<AppState>) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = st.net.subscribe(); // starts buffering live events
    let upto = st.net.current_seq();
    let history = st.net.history_snapshot(upto);
    let live = BroadcastStream::new(rx).filter_map(move |r| match r {
        Ok(ev) if forward_live(&ev, upto) => Some(sse_event(&ev)),
        Ok(_) => None, // already delivered through the history
        Err(_) => None, // skipped lines after a lag – nothing to do
    });
    let stream = tokio_stream::iter(history.into_iter().map(|ev| sse_event(&ev))).chain(live);
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::CaptureEvent;

    fn line(seq: u64) -> CaptureEvent {
        CaptureEvent::Line {
            server_id: 1,
            server_name: "s".into(),
            tool: "tcpdump".into(),
            err: false,
            text: "x".into(),
            ts: "2026-11-09T20:00:00.000Z".into(),
            seq,
        }
    }

    fn status() -> CaptureEvent {
        CaptureEvent::Status { server_id: 1, server_name: "s".into(), state: "running".into(), detail: "".into() }
    }

    #[test]
    fn live_stream_filter() {
        let upto = 10;
        assert!(!forward_live(&line(9), upto), "history line: already replayed");
        assert!(!forward_live(&line(10), upto), "boundary line: already replayed");
        assert!(forward_live(&line(11), upto), "new line");
        // status events have no seq and are never replayed – always forward
        assert!(forward_live(&status(), upto));
        assert!(forward_live(&status(), 0));
    }
}
