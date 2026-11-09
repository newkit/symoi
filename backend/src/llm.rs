//! LLM access for the log analysis: settings and a minimal client for the
//! Anthropic Messages API (raw HTTP – there is no official Rust SDK) and for
//! OpenAI-compatible chat completion endpoints (e.g. a local Ollama / vLLM).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::time::{Duration, Instant};

const KEY: &str = "llm";
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
pub const DEFAULT_ANTHROPIC_URL: &str = "https://api.anthropic.com";
pub const DEFAULT_OPENAI_URL: &str = "http://localhost:11434/v1";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// Models that accept the server-side refusal fallback `fallbacks: "default"`.
const DEFAULT_FALLBACK_MODELS: [&str; 4] = ["claude-fable-5-1", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5"];
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const MAX_RETRIES: u32 = 2;

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

/// Stored settings (including the API key – never sent to API clients).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LlmSettings {
    pub enabled: bool,
    /// "anthropic" or "openai" (OpenAI-compatible chat completions)
    pub provider: String,
    /// empty = provider default
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    /// Anthropic `output_config.effort` (low | medium | high | xhigh | max); empty = omit
    pub effort: String,
    /// Upper bound for the log excerpt sent per analysis (characters).
    pub max_input_chars: usize,
    pub max_output_tokens: u32,
    pub timeout_seconds: u64,
}

impl Default for LlmSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "anthropic".into(),
            base_url: String::new(),
            model: DEFAULT_MODEL.into(),
            api_key: String::new(),
            effort: "medium".into(),
            max_input_chars: 60_000,
            max_output_tokens: 16_000,
            timeout_seconds: 300,
        }
    }
}

/// What the API returns: like LlmSettings, without the key.
#[derive(Debug, Clone, Serialize)]
pub struct LlmSettingsView {
    pub enabled: bool,
    pub provider: String,
    pub base_url: String,
    pub default_base_url: String,
    pub model: String,
    pub has_api_key: bool,
    pub effort: String,
    pub max_input_chars: usize,
    pub max_output_tokens: u32,
    pub timeout_seconds: u64,
}

/// PUT body; `api_key`: omitted/null = keep, "" = remove, otherwise set.
#[derive(Debug, Clone, Deserialize)]
pub struct LlmSettingsInput {
    pub enabled: bool,
    pub provider: String,
    #[serde(default)]
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    #[serde(default)]
    pub effort: String,
    pub max_input_chars: usize,
    pub max_output_tokens: u32,
    pub timeout_seconds: u64,
}

impl LlmSettings {
    pub fn view(&self) -> LlmSettingsView {
        LlmSettingsView {
            enabled: self.enabled,
            provider: self.provider.clone(),
            base_url: self.base_url.clone(),
            default_base_url: default_url(&self.provider).into(),
            model: self.model.clone(),
            has_api_key: !self.api_key.is_empty(),
            effort: self.effort.clone(),
            max_input_chars: self.max_input_chars,
            max_output_tokens: self.max_output_tokens,
            timeout_seconds: self.timeout_seconds,
        }
    }

    /// Apply an input on top of the stored settings (keeps the key if not given).
    pub fn merged(&self, i: LlmSettingsInput) -> LlmSettings {
        LlmSettings {
            enabled: i.enabled,
            provider: i.provider.trim().to_string(),
            base_url: i.base_url.trim().trim_end_matches('/').to_string(),
            model: i.model.trim().to_string(),
            api_key: match i.api_key {
                None => self.api_key.clone(),
                Some(k) => k.trim().to_string(),
            },
            effort: i.effort.trim().to_string(),
            max_input_chars: i.max_input_chars,
            max_output_tokens: i.max_output_tokens,
            timeout_seconds: i.timeout_seconds,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.provider.as_str(), "anthropic" | "openai") {
            return Err("provider must be 'anthropic' or 'openai' (OpenAI-compatible)".into());
        }
        if self.model.is_empty() {
            return Err("model is required".into());
        }
        if !self.base_url.is_empty() && !(self.base_url.starts_with("http://") || self.base_url.starts_with("https://")) {
            return Err("base_url must start with http:// or https://".into());
        }
        if !(self.effort.is_empty() || matches!(self.effort.as_str(), "low" | "medium" | "high" | "xhigh" | "max")) {
            return Err("effort must be empty or one of low, medium, high, xhigh, max".into());
        }
        if !(1_000..=2_000_000).contains(&self.max_input_chars) {
            return Err("max_input_chars must be between 1000 and 2000000".into());
        }
        if !(256..=128_000).contains(&self.max_output_tokens) {
            return Err("max_output_tokens must be between 256 and 128000".into());
        }
        if !(10..=1800).contains(&self.timeout_seconds) {
            return Err("timeout_seconds must be between 10 and 1800".into());
        }
        Ok(())
    }

    /// Usable for analysis right now?
    pub fn ready(&self) -> Result<(), String> {
        if !self.enabled {
            return Err("LLM analysis is disabled – configure and enable it under Settings → LLM".into());
        }
        if self.provider == "anthropic" && self.api_key.is_empty() {
            return Err("no API key configured for the Anthropic API (Settings → LLM)".into());
        }
        self.validate()
    }

    pub fn url(&self) -> String {
        let base = if self.base_url.is_empty() { default_url(&self.provider) } else { self.base_url.as_str() };
        let base = base.trim_end_matches('/');
        match self.provider.as_str() {
            "anthropic" => format!("{base}/v1/messages"),
            _ => format!("{base}/chat/completions"),
        }
    }
}

fn default_url(provider: &str) -> &'static str {
    if provider == "openai" {
        DEFAULT_OPENAI_URL
    } else {
        DEFAULT_ANTHROPIC_URL
    }
}

pub async fn load(pool: &PgPool) -> sqlx::Result<LlmSettings> {
    let row: Option<(Value,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = $1").bind(KEY).fetch_optional(pool).await?;
    Ok(row.and_then(|(v,)| serde_json::from_value(v).ok()).unwrap_or_default())
}

pub async fn save(pool: &PgPool, s: &LlmSettings) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value")
        .bind(KEY)
        .bind(serde_json::to_value(s).expect("llm settings serialize"))
        .execute(pool)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

pub struct LlmRequest<'a> {
    pub system: &'a str,
    pub user: &'a str,
    /// JSON schema of the expected answer (all objects need additionalProperties: false)
    pub schema: &'a Value,
}

#[derive(Debug, Clone)]
pub struct LlmResponse {
    /// The JSON answer (parsed).
    pub json: Value,
    /// Raw text of the answer.
    pub text: String,
    pub model: String,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub latency_ms: u128,
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("{0}")]
    Config(String),
    #[error("LLM request failed: {0}")]
    Http(String),
    #[error("LLM API error {status}: {message}")]
    Api { status: u16, message: String },
    #[error("the model declined the request (refusal{})", category.as_deref().map(|c| format!(", category {c}")).unwrap_or_default())]
    Refusal { category: Option<String> },
    #[error("the answer was cut off at the output limit – increase 'max output tokens' in Settings → LLM")]
    Truncated,
    #[error("the answer is not valid JSON: {0}")]
    BadAnswer(String),
}

/// Build the request body (exposed for tests).
pub fn request_body(s: &LlmSettings, r: &LlmRequest) -> Value {
    match s.provider.as_str() {
        "anthropic" => {
            let mut output_config = json!({ "format": { "type": "json_schema", "schema": r.schema } });
            if !s.effort.is_empty() {
                output_config["effort"] = json!(s.effort);
            }
            let mut body = json!({
                "model": s.model,
                "max_tokens": s.max_output_tokens,
                "system": r.system,
                "messages": [{ "role": "user", "content": r.user }],
                "output_config": output_config,
            });
            if uses_default_fallback(s) {
                body["fallbacks"] = json!("default");
            }
            body
        }
        _ => json!({
            "model": s.model,
            "max_tokens": s.max_output_tokens,
            "messages": [
                { "role": "system", "content": format!("{}\n\nAnswer with a single JSON object matching this JSON schema:\n{}", r.system, r.schema) },
                { "role": "user", "content": r.user },
            ],
            // json_schema is understood by OpenAI, LM Studio, vLLM, llama.cpp and
            // recent Ollama; servers that reject it are retried without (see complete_with)
            "response_format": {
                "type": "json_schema",
                "json_schema": { "name": "answer", "strict": true, "schema": r.schema },
            },
        }),
    }
}

/// Server-side refusal fallback: only on the Anthropic API itself and for
/// models that accept `fallbacks: "default"`.
fn uses_default_fallback(s: &LlmSettings) -> bool {
    let official = s.base_url.is_empty() || s.base_url.trim_end_matches('/') == DEFAULT_ANTHROPIC_URL;
    s.provider == "anthropic" && official && DEFAULT_FALLBACK_MODELS.contains(&s.model.as_str())
}

/// Options for one LLM call.
#[derive(Debug, Clone, Copy)]
pub struct CallOptions {
    /// retries on 429 / 5xx / 529 / connection errors
    pub retries: u32,
    pub timeout: Duration,
}

/// Connection setup must not take long – an unreachable host should fail fast.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

fn http_client(timeout: Duration) -> Result<reqwest::Client, LlmError> {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(timeout)
        .build()
        .map_err(|e| LlmError::Http(e.to_string()))
}

/// Human readable transport error.
fn http_error(url: &str, timeout: Duration, e: &reqwest::Error) -> LlmError {
    let msg = if e.is_connect() {
        // innermost cause, e.g. "Connection refused (os error 111)" or "tcp connect error: deadline has elapsed"
        let mut detail = String::new();
        let mut src = std::error::Error::source(e);
        while let Some(cause) = src {
            detail = cause.to_string();
            src = cause.source();
        }
        if detail.contains("deadline has elapsed") || detail.contains("timed out") {
            detail = format!("no connection within {} s", CONNECT_TIMEOUT.as_secs());
        }
        format!("cannot connect to {url} ({}) – is the server running and reachable from the SymoAI host?",
            if detail.is_empty() { "connection failed".to_string() } else { detail })
    } else if e.is_timeout() {
        format!("no answer from {url} within {} s (connect timeout {} s)", timeout.as_secs(), CONNECT_TIMEOUT.as_secs())
    } else {
        format!("{url}: {e}")
    };
    LlmError::Http(msg)
}

fn error_message(payload: &Value) -> String {
    // Anthropic: {"type":"error","error":{"type","message"}}; OpenAI: {"error":{"message"}} or {"error": "..."}
    payload["error"]["message"]
        .as_str()
        .or_else(|| payload["error"].as_str())
        .or_else(|| payload["message"].as_str())
        .unwrap_or("no error message")
        .to_string()
}

/// Send the request (with retries on 429 / 5xx / 529 / connection errors).
pub async fn complete(s: &LlmSettings, r: &LlmRequest<'_>) -> Result<LlmResponse, LlmError> {
    complete_with(s, r, CallOptions { retries: MAX_RETRIES, timeout: Duration::from_secs(s.timeout_seconds) }).await
}

pub async fn complete_with(s: &LlmSettings, r: &LlmRequest<'_>, opts: CallOptions) -> Result<LlmResponse, LlmError> {
    s.validate().map_err(LlmError::Config)?;
    let client = http_client(opts.timeout)?;
    let url = s.url();
    let mut body = request_body(s, r);
    let started = Instant::now();
    let mut attempt = 0;
    loop {
        let mut req = client.post(&url).json(&body);
        req = match s.provider.as_str() {
            "anthropic" => {
                let mut q = req.header("x-api-key", &s.api_key).header("anthropic-version", ANTHROPIC_VERSION);
                if uses_default_fallback(s) {
                    q = q.header("anthropic-beta", FALLBACK_BETA);
                }
                q
            }
            _ if !s.api_key.is_empty() => req.bearer_auth(&s.api_key),
            _ => req,
        };
        let result = req.send().await;
        let retryable_wait = match &result {
            Err(e) if e.is_connect() || e.is_timeout() => Some(Duration::from_secs(2u64 << attempt)),
            Ok(resp) if resp.status().as_u16() == 429 || resp.status().is_server_error() => {
                let after = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(2u64 << attempt);
                Some(Duration::from_secs(after.min(30)))
            }
            _ => None,
        };
        if let (Some(wait), true) = (retryable_wait, attempt < opts.retries) {
            attempt += 1;
            tracing::warn!("LLM request failed, retry {attempt}/{} in {}s", opts.retries, wait.as_secs());
            tokio::time::sleep(wait).await;
            continue;
        }
        let resp = result.map_err(|e| http_error(&url, opts.timeout, &e))?;
        let status = resp.status();
        let payload: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let message = error_message(&payload);
            // OpenAI-compatible servers differ in which response_format types they
            // accept: retry once without it (the prompt asks for JSON anyway)
            if s.provider != "anthropic"
                && status.as_u16() == 400
                && body.get("response_format").is_some()
                && message.to_lowercase().contains("response_format")
            {
                tracing::info!("LLM server rejected response_format ({message}) – retrying without it");
                body.as_object_mut().map(|o| o.remove("response_format"));
                continue;
            }
            return Err(LlmError::Api { status: status.as_u16(), message });
        }
        let mut out = parse_response(&s.provider, &payload)?;
        out.latency_ms = started.elapsed().as_millis();
        return Ok(out);
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    /// display name if the provider reports one, otherwise the id
    pub name: String,
}

/// Base URL of the provider without trailing slash.
fn base(s: &LlmSettings) -> String {
    let b = if s.base_url.is_empty() { default_url(&s.provider) } else { s.base_url.as_str() };
    b.trim_end_matches('/').to_string()
}

/// Models offered by the provider: Anthropic Models API (`GET /v1/models`,
/// paginated) or OpenAI-compatible `GET /models` (also Ollama, vLLM, …).
pub async fn list_models(s: &LlmSettings) -> Result<Vec<ModelInfo>, LlmError> {
    if !matches!(s.provider.as_str(), "anthropic" | "openai") {
        return Err(LlmError::Config("provider must be 'anthropic' or 'openai'".into()));
    }
    if s.provider == "anthropic" && s.api_key.is_empty() {
        return Err(LlmError::Config("an API key is needed to list the models".into()));
    }
    let timeout = Duration::from_secs(s.timeout_seconds.clamp(10, 60));
    let client = http_client(timeout)?;
    let mut models = Vec::new();
    let mut after: Option<String> = None;
    for _page in 0..20 {
        let req = if s.provider == "anthropic" {
            let mut q = vec![("limit".to_string(), "1000".to_string())];
            if let Some(a) = &after {
                q.push(("after_id".into(), a.clone()));
            }
            client
                .get(format!("{}/v1/models", base(s)))
                .query(&q)
                .header("x-api-key", &s.api_key)
                .header("anthropic-version", ANTHROPIC_VERSION)
        } else {
            let r = client.get(format!("{}/models", base(s)));
            if s.api_key.is_empty() { r } else { r.bearer_auth(&s.api_key) }
        };
        let url = if s.provider == "anthropic" { format!("{}/v1/models", base(s)) } else { format!("{}/models", base(s)) };
        let resp = req.send().await.map_err(|e| http_error(&url, timeout, &e))?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(LlmError::Api { status: status.as_u16(), message: error_message(&v) });
        }
        for m in v["data"].as_array().into_iter().flatten() {
            if let Some(id) = m["id"].as_str() {
                let name = m["display_name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id);
                models.push(ModelInfo { id: id.to_string(), name: name.to_string() });
            }
        }
        // only the Anthropic API paginates
        if s.provider == "anthropic" && v["has_more"] == true {
            match v["last_id"].as_str() {
                Some(last) => after = Some(last.to_string()),
                None => break,
            }
        } else {
            break;
        }
    }
    models.dedup_by(|a, b| a.id == b.id);
    Ok(models)
}

/// Interpret a successful response body (exposed for tests).
pub fn parse_response(provider: &str, v: &Value) -> Result<LlmResponse, LlmError> {
    let (text, model, input_tokens, output_tokens) = if provider == "anthropic" {
        match v["stop_reason"].as_str() {
            Some("refusal") => {
                return Err(LlmError::Refusal { category: v["stop_details"]["category"].as_str().map(str::to_string) })
            }
            Some("max_tokens") => return Err(LlmError::Truncated),
            _ => {}
        }
        let text: String = v["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect();
        (text, v["model"].as_str(), v["usage"]["input_tokens"].as_u64(), v["usage"]["output_tokens"].as_u64())
    } else {
        let choice = &v["choices"][0];
        if choice["finish_reason"] == "length" {
            return Err(LlmError::Truncated);
        }
        let text = choice["message"]["content"].as_str().unwrap_or_default().to_string();
        (text, v["model"].as_str(), v["usage"]["prompt_tokens"].as_u64(), v["usage"]["completion_tokens"].as_u64())
    };
    let json = extract_json(&text).ok_or_else(|| {
        let snippet: String = text.chars().take(200).collect();
        LlmError::BadAnswer(if snippet.is_empty() { "empty answer".into() } else { snippet })
    })?;
    Ok(LlmResponse {
        json,
        text,
        model: model.unwrap_or_default().to_string(),
        input_tokens,
        output_tokens,
        latency_ms: 0,
    })
}

/// The answer as JSON object: the whole text, or the outermost {...} in it
/// (models without enforced structured output sometimes add prose/fences).
pub fn extract_json(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    let (start, end) = (t.find('{')?, t.rfind('}')?);
    (start < end).then(|| serde_json::from_str::<Value>(&t[start..=end]).ok()).flatten().filter(Value::is_object)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::State, http::HeaderMap, routing::post, Json, Router};
    use std::sync::{Arc, Mutex};

    fn schema() -> Value {
        json!({"type": "object", "additionalProperties": false, "required": ["status"],
               "properties": {"status": {"type": "string"}}})
    }

    #[test]
    fn settings_validation_and_merge() {
        let s = LlmSettings::default();
        assert!(s.validate().is_ok());
        assert!(s.ready().is_err(), "disabled by default");
        let on = LlmSettings { enabled: true, api_key: "k".into(), ..Default::default() };
        assert!(on.ready().is_ok());
        let local = LlmSettings { enabled: true, provider: "openai".into(), model: "llama3".into(), ..Default::default() };
        assert!(local.ready().is_ok(), "OpenAI-compatible local servers need no key");
        for bad in [
            LlmSettings { provider: "x".into(), ..Default::default() },
            LlmSettings { model: "".into(), ..Default::default() },
            LlmSettings { base_url: "ftp://x".into(), ..Default::default() },
            LlmSettings { effort: "extreme".into(), ..Default::default() },
            LlmSettings { max_output_tokens: 10, ..Default::default() },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
        let stored = LlmSettings { api_key: "secret".into(), ..Default::default() };
        let input = |key: Option<&str>| LlmSettingsInput {
            enabled: true, provider: "anthropic".into(), base_url: "https://proxy/".into(), model: "m".into(),
            api_key: key.map(str::to_string), effort: "".into(), max_input_chars: 5000, max_output_tokens: 1000, timeout_seconds: 60,
        };
        assert_eq!(stored.merged(input(None)).api_key, "secret", "omitted key is kept");
        assert_eq!(stored.merged(input(Some(""))).api_key, "", "empty key removes it");
        assert_eq!(stored.merged(input(Some("new"))).api_key, "new");
        assert_eq!(stored.merged(input(None)).base_url, "https://proxy");
        let v = serde_json::to_value(stored.view()).unwrap();
        assert!(v.get("api_key").is_none() && v["has_api_key"] == true, "key never in the view");
    }

    #[test]
    fn urls() {
        assert_eq!(LlmSettings::default().url(), "https://api.anthropic.com/v1/messages");
        let o = LlmSettings { provider: "openai".into(), ..Default::default() };
        assert_eq!(o.url(), "http://localhost:11434/v1/chat/completions");
        let p = LlmSettings { base_url: "https://gw.example.com/".into(), ..Default::default() };
        assert_eq!(p.url(), "https://gw.example.com/v1/messages");
    }

    #[test]
    fn anthropic_body_shape() {
        let s = LlmSettings { api_key: "k".into(), ..Default::default() };
        let sc = schema();
        let b = request_body(&s, &LlmRequest { system: "sys", user: "usr", schema: &sc });
        assert_eq!(b["model"], "claude-opus-5-5");
        assert_eq!(b["system"], "sys");
        assert_eq!(b["messages"][0], json!({"role": "user", "content": "usr"}));
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
        assert_eq!(b["output_config"]["format"]["schema"], sc);
        assert_eq!(b["output_config"]["effort"], "medium");
        assert_eq!(b["fallbacks"], "default");
        assert!(b.get("thinking").is_none(), "thinking is always on for Opus 5.5 – not sent");
        // no fallback for other models or proxies
        let h = LlmSettings { model: "claude-haiku-5-5".into(), effort: "".into(), ..Default::default() };
        let b = request_body(&h, &LlmRequest { system: "s", user: "u", schema: &sc });
        assert!(b.get("fallbacks").is_none() && b["output_config"].get("effort").is_none());
        let px = LlmSettings { base_url: "https://proxy.local".into(), ..Default::default() };
        assert!(request_body(&px, &LlmRequest { system: "s", user: "u", schema: &sc }).get("fallbacks").is_none());
    }

    #[test]
    fn parse_responses() {
        let ok = json!({"model": "claude-opus-5-5", "stop_reason": "end_turn",
            "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "{\"status\": \"ok\"}"}],
            "usage": {"input_tokens": 10, "output_tokens": 5}});
        let r = parse_response("anthropic", &ok).unwrap();
        assert_eq!(r.json, json!({"status": "ok"}));
        assert_eq!((r.input_tokens, r.output_tokens), (Some(10), Some(5)));
        let refusal = json!({"stop_reason": "refusal", "stop_details": {"category": "cyber"}, "content": []});
        assert!(matches!(parse_response("anthropic", &refusal), Err(LlmError::Refusal { category: Some(c) }) if c == "cyber"));
        assert!(matches!(parse_response("anthropic", &json!({"stop_reason": "max_tokens", "content": []})), Err(LlmError::Truncated)));
        let oa = json!({"model": "llama3", "choices": [{"finish_reason": "stop",
            "message": {"content": "Here you go:\n```json\n{\"status\": \"ok\"}\n```"}}],
            "usage": {"prompt_tokens": 7, "completion_tokens": 3}});
        let r = parse_response("openai", &oa).unwrap();
        assert_eq!(r.json["status"], "ok");
        assert_eq!(r.input_tokens, Some(7));
        let bad = json!({"choices": [{"finish_reason": "stop", "message": {"content": "no json here"}}]});
        assert!(matches!(parse_response("openai", &bad), Err(LlmError::BadAnswer(_))));
    }

    #[test]
    fn json_extraction() {
        assert_eq!(extract_json(" {\"a\":1} "), Some(json!({"a": 1})));
        assert_eq!(extract_json("text {\"a\": {\"b\": 2}} more"), Some(json!({"a": {"b": 2}})));
        assert_eq!(extract_json("[1,2]"), None);
        assert_eq!(extract_json(""), None);
    }

    // ---- against a local mock server ----

    #[derive(Clone, Default)]
    struct Mock {
        calls: Arc<Mutex<Vec<(HeaderMap, Value)>>>,
        /// number of initial calls answered with 529 overloaded
        fail_first: Arc<Mutex<u32>>,
    }

    async fn mock_anthropic(State(m): State<Mock>, headers: HeaderMap, Json(body): Json<Value>) -> axum::response::Response {
        use axum::response::IntoResponse;
        m.calls.lock().unwrap().push((headers, body));
        let mut f = m.fail_first.lock().unwrap();
        if *f > 0 {
            *f -= 1;
            return (
                axum::http::StatusCode::from_u16(529).unwrap(),
                [("retry-after", "0")],
                Json(json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}})),
            )
                .into_response();
        }
        Json(json!({"model": "claude-opus-5-5", "stop_reason": "end_turn",
            "content": [{"type": "text", "text": "{\"status\": \"ok\"}"}],
            "usage": {"input_tokens": 3, "output_tokens": 2}}))
        .into_response()
    }

    async fn serve(m: Mock) -> String {
        let app = Router::new()
            .route("/v1/messages", post(mock_anthropic))
            .route("/v1/chat/completions", post(|Json(_b): Json<Value>| async {
                Json(json!({"model": "local", "choices": [{"finish_reason": "stop", "message": {"content": "{\"status\": \"ok\"}"}}]}))
            }))
            .route("/v1/models", axum::routing::get(|headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                if headers.get("x-api-key").map(|v| v != "sk-test").unwrap_or(true) {
                    return (axum::http::StatusCode::UNAUTHORIZED, Json(json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}})));
                }
                // two pages
                if q.get("after_id").map(String::as_str) == Some("claude-opus-5-5") {
                    (axum::http::StatusCode::OK, Json(json!({"data": [{"id": "claude-haiku-5-5", "display_name": "Claude Haiku 5.5"}], "has_more": false, "last_id": "claude-haiku-5-5"})))
                } else {
                    (axum::http::StatusCode::OK, Json(json!({"data": [{"id": "claude-opus-5-5", "display_name": "Claude Opus 5.5"}], "has_more": true, "last_id": "claude-opus-5-5"})))
                }
            }))
            .route("/v1/openai/models", axum::routing::get(|| async {
                Json(json!({"object": "list", "data": [{"id": "llama3.3:70b", "object": "model"}, {"id": "qwen3:32b", "object": "model"}]}))
            }))
            // LM Studio-like: rejects response_format types it does not know
            .route("/strict/v1/chat/completions", post(|Json(b): Json<Value>| async move {
                if b.get("response_format").is_some() {
                    return (axum::http::StatusCode::BAD_REQUEST, Json(json!({"error": "'response_format.type' must be 'json_schema' or 'text'"})));
                }
                (axum::http::StatusCode::OK, Json(json!({"model": "local", "choices": [{"finish_reason": "stop", "message": {"content": "{\"status\": \"ok\"}"}}]})))
            }))
            .route("/bad/v1/messages", post(|| async {
                (axum::http::StatusCode::UNAUTHORIZED, Json(json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}})))
            }))
            .with_state(m);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn anthropic_roundtrip_with_retry_and_headers() {
        let m = Mock::default();
        *m.fail_first.lock().unwrap() = 1;
        let base = serve(m.clone()).await;
        let s = LlmSettings { enabled: true, base_url: base.clone(), api_key: "sk-test".into(), ..Default::default() };
        let sc = schema();
        let r = complete(&s, &LlmRequest { system: "s", user: "u", schema: &sc }).await.unwrap();
        assert_eq!(r.json["status"], "ok");
        let calls = m.calls.lock().unwrap();
        assert_eq!(calls.len(), 2, "one retry after 529");
        let (h, b) = &calls[1];
        assert_eq!(h["x-api-key"], "sk-test");
        assert_eq!(h["anthropic-version"], ANTHROPIC_VERSION);
        assert!(h.get("anthropic-beta").is_none(), "no fallback beta against a non-official base URL");
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
        drop(calls);

        let bad = LlmSettings { base_url: format!("{base}/bad"), ..s.clone() };
        let e = complete(&bad, &LlmRequest { system: "s", user: "u", schema: &sc }).await.unwrap_err();
        assert!(matches!(&e, LlmError::Api { status: 401, message } if message.contains("invalid x-api-key")), "{e}");

        let oa = LlmSettings { provider: "openai".into(), base_url: format!("{base}/v1"), model: "local".into(), api_key: "".into(), ..s };
        assert_eq!(complete(&oa, &LlmRequest { system: "s", user: "u", schema: &sc }).await.unwrap().json["status"], "ok");
    }

    #[tokio::test]
    async fn list_models_both_providers() {
        let base = serve(Mock::default()).await;
        let a = LlmSettings { base_url: base.clone(), api_key: "sk-test".into(), ..Default::default() };
        let m = list_models(&a).await.unwrap();
        assert_eq!(m, vec![
            ModelInfo { id: "claude-opus-5-5".into(), name: "Claude Opus 5.5".into() },
            ModelInfo { id: "claude-haiku-5-5".into(), name: "Claude Haiku 5.5".into() },
        ], "both pages");
        let wrong = LlmSettings { api_key: "nope".into(), ..a.clone() };
        assert!(matches!(list_models(&wrong).await, Err(LlmError::Api { status: 401, .. })));
        assert!(matches!(list_models(&LlmSettings { api_key: "".into(), ..a }).await, Err(LlmError::Config(_))));
        let o = LlmSettings { provider: "openai".into(), base_url: format!("{base}/v1/openai"), ..Default::default() };
        let m = list_models(&o).await.unwrap();
        assert_eq!(m.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), vec!["llama3.3:70b", "qwen3:32b"]);
        assert_eq!(m[0].name, "llama3.3:70b", "no display name: id");
    }

    #[test]
    fn openai_body_uses_json_schema() {
        let s = LlmSettings { provider: "openai".into(), model: "m".into(), ..Default::default() };
        let sc = schema();
        let b = request_body(&s, &LlmRequest { system: "sys", user: "u", schema: &sc });
        assert_eq!(b["response_format"]["type"], "json_schema");
        assert_eq!(b["response_format"]["json_schema"]["schema"], sc);
        assert!(b["messages"][0]["content"].as_str().unwrap().contains("JSON schema"), "prompt asks for JSON as fallback");
    }

    #[tokio::test]
    async fn retries_without_response_format_when_rejected() {
        let base = serve(Mock::default()).await;
        let s = LlmSettings { provider: "openai".into(), base_url: format!("{base}/strict/v1"), model: "local".into(), ..Default::default() };
        let sc = schema();
        let r = complete(&s, &LlmRequest { system: "s", user: "u", schema: &sc }).await.unwrap();
        assert_eq!(r.json["status"], "ok");
    }

    #[tokio::test]
    async fn unreachable_server_fails_fast_with_clear_message() {
        // nothing listens on port 9 (discard) locally: immediate connection refused
        let s = LlmSettings { provider: "openai".into(), base_url: "http://127.0.0.1:9/v1".into(), model: "m".into(), ..Default::default() };
        let sc = schema();
        let started = Instant::now();
        let e = complete_with(&s, &LlmRequest { system: "s", user: "u", schema: &sc }, CallOptions { retries: 0, timeout: Duration::from_secs(30) })
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("cannot connect to http://127.0.0.1:9/v1/chat/completions"), "{e}");
        assert!(e.contains("reachable from the SymoAI host"), "{e}");
        assert!(started.elapsed() < Duration::from_secs(5), "no retries in the test call");
        let m = list_models(&s).await.unwrap_err().to_string();
        assert!(m.contains("cannot connect to http://127.0.0.1:9/v1/models"), "{m}");
    }
}
