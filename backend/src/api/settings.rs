use super::ApiJson;
use crate::{
    error::{AppError, AppResult},
    settings::{self, Settings},
    AppState,
};
use axum::{extract::State, Json};

pub async fn get(State(st): State<AppState>) -> AppResult<Json<Settings>> {
    Ok(Json(settings::load(&st.pool).await?))
}

pub async fn put(State(st): State<AppState>, ApiJson(s): ApiJson<Settings>) -> AppResult<Json<Settings>> {
    s.validate().map_err(AppError::BadRequest)?;
    settings::save(&st.pool, &s).await?;
    Ok(Json(s))
}
