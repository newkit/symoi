use super::ApiJson;
use crate::{
    error::{AppError, AppResult},
    llm::{self, LlmRequest, LlmSettingsInput, LlmSettingsView},
    settings::{self, Settings},
    AppState,
};
use axum::{body::Bytes, extract::State, Json};
use serde_json::{json, Value};

pub async fn get(State(st): State<AppState>) -> AppResult<Json<Settings>> {
    Ok(Json(settings::load(&st.pool).await?))
}

pub async fn put(State(st): State<AppState>, ApiJson(s): ApiJson<Settings>) -> AppResult<Json<Settings>> {
    s.validate().map_err(AppError::BadRequest)?;
    settings::save(&st.pool, &s).await?;
    Ok(Json(s))
}

// ---- LLM (log analysis) ----

pub async fn get_llm(State(st): State<AppState>) -> AppResult<Json<LlmSettingsView>> {
    Ok(Json(llm::load(&st.pool).await?.view()))
}

pub async fn put_llm(State(st): State<AppState>, ApiJson(input): ApiJson<LlmSettingsInput>) -> AppResult<Json<LlmSettingsView>> {
    let merged = llm::load(&st.pool).await?.merged(input);
    merged.validate().map_err(AppError::BadRequest)?;
    llm::save(&st.pool, &merged).await?;
    Ok(Json(merged.view()))
}

/// Send a tiny request with the stored settings – or with unsaved form values
/// given in the body (an omitted api_key uses the stored key).
pub async fn test_llm(State(st): State<AppState>, body: Bytes) -> AppResult<Json<Value>> {
    let stored = llm::load(&st.pool).await?;
    let s = if body.iter().all(u8::is_ascii_whitespace) {
        stored
    } else {
        let input: LlmSettingsInput =
            serde_json::from_slice(&body).map_err(|e| AppError::BadRequest(format!("invalid body: {e}")))?;
        stored.merged(input)
    };
    if let Err(e) = s.validate() {
        return Ok(Json(json!({ "success": false, "message": e })));
    }
    if s.provider == "anthropic" && s.api_key.is_empty() {
        return Ok(Json(json!({ "success": false, "message": "no API key configured" })));
    }
    let schema = json!({"type": "object", "additionalProperties": false, "required": ["status"],
                        "properties": {"status": {"type": "string", "enum": ["ok"]}}});
    let req = LlmRequest { system: "You are a connectivity check.", user: "Answer with status \"ok\".", schema: &schema };
    // fail fast: no retries; local servers may need a while to load the model
    let opts = llm::CallOptions { retries: 0, timeout: std::time::Duration::from_secs(s.timeout_seconds.min(120)) };
    Ok(Json(match llm::complete_with(&s, &req, opts).await {
        Ok(r) => json!({
            "success": true,
            "message": format!("{} answered in {} ms", if r.model.is_empty() { &s.model } else { &r.model }, r.latency_ms),
            "latency_ms": r.latency_ms as u64,
        }),
        Err(e) => json!({ "success": false, "message": e.to_string() }),
    }))
}

/// Models offered by the provider – with the stored settings or with unsaved
/// form values given in the body (an omitted api_key uses the stored key).
pub async fn list_llm_models(State(st): State<AppState>, body: Bytes) -> AppResult<Json<Value>> {
    let stored = llm::load(&st.pool).await?;
    let s = if body.iter().all(u8::is_ascii_whitespace) {
        stored
    } else {
        let input: LlmSettingsInput =
            serde_json::from_slice(&body).map_err(|e| AppError::BadRequest(format!("invalid body: {e}")))?;
        stored.merged(input)
    };
    let models = llm::list_models(&s).await.map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(json!({ "models": models })))
}

/// Global SNMP default (community for v1 / v2c devices without their own);
/// admins only, the community is never returned.
pub async fn get_snmp(State(st): State<AppState>) -> AppResult<Json<crate::snmp::SnmpDefaultsView>> {
    Ok(Json(crate::snmp::load_defaults(&st.pool).await?.view()))
}

pub async fn put_snmp(
    State(st): State<AppState>,
    ApiJson(input): ApiJson<crate::snmp::SnmpDefaultsInput>,
) -> AppResult<Json<crate::snmp::SnmpDefaultsView>> {
    let merged = crate::snmp::load_defaults(&st.pool).await?.merged(&input).map_err(AppError::BadRequest)?;
    crate::snmp::save_defaults(&st.pool, &merged).await?;
    Ok(Json(merged.view()))
}
