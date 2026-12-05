//! MAC trace and MAC history (see macs.rs).

use crate::{
    error::{AppError, AppResult},
    macs::{self, History, TraceQuery, TraceResult},
    AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct TraceParams {
    q: Option<String>,
}

/// GET /api/mac-trace?q=<MAC, part of a MAC or IPv4 address>
pub async fn trace(State(st): State<AppState>, Query(p): Query<TraceParams>) -> AppResult<Json<TraceResult>> {
    let q = TraceQuery::parse(p.q.as_deref().unwrap_or_default()).map_err(AppError::BadRequest)?;
    Ok(Json(macs::trace(&st.pool, &q).await?))
}

/// GET /api/servers/:id/mac-history
pub async fn history(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<History>> {
    crate::db::server_row(&st.pool, id).await?.ok_or_else(|| AppError::NotFound("server not found".into()))?;
    Ok(Json(macs::history(&st.pool, id).await?))
}
