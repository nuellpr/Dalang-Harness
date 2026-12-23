use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::provider::{
    append_utf8_stream_chunk, extract_mcp_tool_calls, extract_proposals, read_http_error_snippet,
    FileProposal, ProviderAdapter, ProviderError, ProviderRequest, ProviderResponse,
    ReasoningEffort, Role, TokenUsage, ToolCall,
};

pub const SECONDARY_PROVIDER_NAME: &str = "anthropic";
const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const DEFAULT_MAX_TOKENS: u32 = 4096;
const MAX_STREAM_BUFFER_BYTES: usize = 16 * 1024 * 1024;
const MAX_STREAM_TOOL_INDEX: usize = 64;

/// Secondary provider adapter (Anthropic Messages API format).
/// API keys are read from environment variables and redacted from Debug output.
pub struct SecondaryProvider {
    client: Client,
    base_url: String,
    api_key: String,
    max_context_chars: usize,
}

impl fmt::Debug for SecondaryProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecondaryProvider")
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("max_context_chars", &self.max_context_chars)
            .finish()
    }
}

fn first_non_empty_env(vars: &[&str]) -> Option<String> {
    for var in vars {
        if let Some(val) = crate::extensions::resolve_secret_env(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

impl SecondaryProvider {
    /// Builds the adapter using `HARNESS_ANTHROPIC_API_KEY` or `ANTHROPIC_API_KEY`.
    pub fn from_env() -> Result<Self, ProviderError> {
        let api_key = first_non_empty_env(&["HARNESS_ANTHROPIC_API_KEY", "ANTHROPIC_API_KEY"])
            .ok_or_else(|| ProviderError::MissingCredentials {
                provider: SECONDARY_PROVIDER_NAME.to_string(),
                env_var: "ANTHROPIC_API_KEY".to_string(),
                guidance: "Atur env ANTHROPIC_API_KEY (atau HARNESS_ANTHROPIC_API_KEY) sebelum mengirim. Draf tugas Anda tetap tersimpan.".to_string(),
            })?;

        let base_url = first_non_empty_env(&["HARNESS_ANTHROPIC_BASE_URL"])
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());

        Self::with_config(api_key, base_url, 150_000)
    }

    pub fn with_config(
        api_key: impl Into<String>,
        base_url: impl Into<String>,
        max_context_chars: usize,
    ) -> Result<Self, ProviderError> {
        let api_key = api_key.into();
        if api_key.trim().is_empty() {
            return Err(ProviderError::MissingCredentials {
                provider: SECONDARY_PROVIDER_NAME.to_string(),
                env_var: "ANTHROPIC_API_KEY".to_string(),
                guidance: "Atur env ANTHROPIC_API_KEY sebelum mengirim.".to_string(),
            });
        }
        let base_url = base_url.into();
        let base_url = base_url.trim().trim_end_matches('/').to_string();
        if !crate::provider::is_allowed_provider_base_url(&base_url) {
            return Err(ProviderError::Http(format!(
                "Base URL penyedia '{base_url}' ditolak: wajib https:// (http:// hanya diizinkan untuk localhost/127.0.0.1)."
            )));
        }
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| ProviderError::Http(format!("Gagal inisialisasi HTTP client: {e}")))?;

        Ok(Self {
            client,
            base_url,
            api_key,
            max_context_chars,
        })
    }
}

#[derive(Debug, Serialize)]
struct AnthropicMessage {
    role: &'static str,
    content: serde_json::Value,
}

#[derive(Debug, Serialize)]
struct AnthropicToolDef<'a> {
    name: &'a str,
    description: &'a str,
    input_schema: &'a serde_json::Value,
}

#[derive(Debug, Serialize)]
struct AnthropicThinking {
    #[serde(rename = "type")]
    kind: &'static str,
    budget_tokens: u32,
}

#[derive(Debug, Serialize)]
struct AnthropicRequest<'a> {
    model: String,
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<serde_json::Value>,
    messages: Vec<AnthropicMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<AnthropicToolDef<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<AnthropicThinking>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
}

fn push_user_block(messages: &mut Vec<AnthropicMessage>, block: serde_json::Value) {
    if let Some(last) = messages.last_mut() {
        if last.role == "user" {
            match &mut last.content {
                serde_json::Value::Array(arr) => {
                    arr.push(block);
                    return;
                }
                serde_json::Value::String(s) => {
                    let prev_text = std::mem::take(s);
                    let mut arr = Vec::new();
                    if !prev_text.is_empty() {
                        arr.push(serde_json::json!({
                            "type": "text",
                            "text": prev_text,
                        }));
                    }
                    arr.push(block);
                    last.content = serde_json::Value::Array(arr);
                    return;
                }
                _ => {}
            }
        }
    }
    messages.push(AnthropicMessage {
        role: "user",
        content: serde_json::Value::Array(vec![block]),
    });
}

fn build_anthropic_payload(request: &ProviderRequest, stream: bool) -> AnthropicRequest<'_> {
    let mut system_parts = Vec::new();
    if let Some(ctx_block) = request.render_context_block() {
        system_parts.push(ctx_block);
    }

    let mut messages: Vec<AnthropicMessage> = Vec::with_capacity(request.history.len());
    for msg in &request.history {
        match msg.role {
            Role::System => system_parts.push(msg.text.clone()),
            Role::User => {
                if let Some(last) = messages.last() {
                    if last.role == "user" {
                        push_user_block(
                            &mut messages,
                            serde_json::json!({
                                "type": "text",
                                "text": msg.text,
                            }),
                        );
                        continue;
                    }
                }
                messages.push(AnthropicMessage {
                    role: "user",
                    content: serde_json::Value::String(msg.text.clone()),
                });
            }
            Role::Assistant => {
                if msg.text.is_empty()
                    && msg.tool_calls.is_empty()
                    && msg.thinking_blocks.is_empty()
                {
                    continue;
                }
                let mut blocks = msg.thinking_blocks.clone();
                if !msg.text.is_empty() {
                    blocks.push(serde_json::json!({
                        "type": "text",
                        "text": msg.text,
                    }));
                }
                for tc in &msg.tool_calls {
                    blocks.push(serde_json::json!({
                        "type": "tool_use",
                        "id": tc.id,
                        "name": tc.name,
                        "input": tc.arguments,
                    }));
                }
                if let Some(last) = messages.last_mut() {
                    if last.role == "assistant" {
                        match &mut last.content {
                            serde_json::Value::Array(arr) => arr.extend(blocks),
                            serde_json::Value::String(s) => {
                                let mut merged = Vec::new();
                                if !s.is_empty() {
                                    merged.push(serde_json::json!({
                                        "type": "text",
                                        "text": s.clone(),
                                    }));
                                }
                                merged.extend(blocks);
                                last.content = serde_json::Value::Array(merged);
                            }
                            _ => {}
                        }
                        continue;
                    }
                }
                if msg.tool_calls.is_empty() && msg.thinking_blocks.is_empty() {
                    messages.push(AnthropicMessage {
                        role: "assistant",
                        content: serde_json::Value::String(msg.text.clone()),
                    });
                } else {
                    messages.push(AnthropicMessage {
                        role: "assistant",
                        content: serde_json::Value::Array(blocks),
                    });
                }
            }
            Role::Tool => {
                let block = serde_json::json!({
                    "type": "tool_result",
                    "tool_use_id": msg.tool_call_id.clone().unwrap_or_default(),
                    "content": msg.text,
                });
                push_user_block(&mut messages, block);
            }
        }
    }

    let system = if system_parts.is_empty() {
        None
    } else {
        Some(serde_json::json!([{
            "type": "text",
            "text": system_parts.join("\n\n"),
            "cache_control": { "type": "ephemeral" }
        }]))
    };

    let tools = if request.tools.is_empty() {
        None
    } else {
        Some(
            request
                .tools
                .iter()
                .map(|t| AnthropicToolDef {
                    name: &t.name,
                    description: &t.description,
                    input_schema: &t.parameters,
                })
                .collect(),
        )
    };

    let (max_tokens, thinking) =
        anthropic_thinking_for(&request.model.model, request.reasoning_effort);
    AnthropicRequest {
        model: request.model.model.clone(),
        max_tokens,
        system,
        messages,
        tools,
        thinking,
        stream: if stream { Some(true) } else { None },
    }
}

fn rate_limit_error(headers: &reqwest::header::HeaderMap) -> ProviderError {
    let retry_after = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match retry_after {
        Some(val) if val.parse::<u64>().is_ok() => ProviderError::Http(format!(
            "Batas laju penyedia kedua tercapai (HTTP 429). Coba lagi setelah {val} detik atau ganti model dengan /models."
        )),
        Some(val) => ProviderError::Http(format!(
            "Batas laju penyedia kedua tercapai (HTTP 429, Retry-After: {val}). Coba lagi nanti atau ganti model dengan /models."
        )),
        None => ProviderError::Http(
            "Batas laju penyedia kedua tercapai (HTTP 429). Coba lagi beberapa saat atau ganti model dengan /models."
                .into(),
        ),
    }
}

fn transient_retry_delay(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
    attempt: u32,
) -> Option<Duration> {
    // OpenCode/OpenAI/Anthropic SDK parity: maxRetries = 2 (3 attempts total), retry on
    // 408/409/429 and 5xx, exponential backoff 1s -> 2s, honoring Retry-After up to 15s.
    if attempt >= 2 {
        return None;
    }
    let code = status.as_u16();
    let is_retryable = matches!(code, 408 | 409 | 429) || (500..=599).contains(&code);
    if !is_retryable {
        return None;
    }
    let secs = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|s| s.clamp(1, 15))
        .unwrap_or_else(|| 1u64 << attempt);
    Some(Duration::from_secs(secs))
}

fn anthropic_thinking_for(
    model_name: &str,
    effort: Option<ReasoningEffort>,
) -> (u32, Option<AnthropicThinking>) {
    let lower = model_name.to_ascii_lowercase();
    if lower.starts_with("claude-3-5-")
        || lower.starts_with("claude-3.5-")
        || lower.starts_with("claude-3-sonnet")
        || lower.starts_with("claude-3-haiku")
        || lower.starts_with("claude-3-opus")
        || lower.starts_with("claude-instant")
        || lower.starts_with("claude-2")
    {
        return (DEFAULT_MAX_TOKENS, None);
    }
    let Some(e) = effort else {
        return (DEFAULT_MAX_TOKENS, None);
    };
    let budget = match e {
        ReasoningEffort::Low => 2048,
        ReasoningEffort::Medium => 4096,
        ReasoningEffort::High => 8192,
        ReasoningEffort::XHigh | ReasoningEffort::Max => 16384,
    };
    (
        budget + DEFAULT_MAX_TOKENS,
        Some(AnthropicThinking {
            kind: "enabled",
            budget_tokens: budget,
        }),
    )
}

#[derive(Debug, Deserialize)]
struct AnthropicContentBlock {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    data: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    input: Option<serde_json::Value>,
}

fn extract_anthropic_blocks(
    blocks: Vec<AnthropicContentBlock>,
) -> (String, Vec<ToolCall>, Vec<serde_json::Value>) {
    let mut texts = Vec::new();
    let mut tool_calls = Vec::new();
    let mut thinking_blocks = Vec::new();
    for (idx, b) in blocks.into_iter().enumerate() {
        if b.kind == "text" {
            if let Some(t) = b.text {
                texts.push(t);
            }
        } else if b.kind == "tool_use" {
            if let Some(name) = b.name {
                tool_calls.push(ToolCall {
                    id: b.id.unwrap_or_else(|| format!("toolu_{idx}_{name}")),
                    name,
                    arguments: b.input.unwrap_or_else(|| serde_json::json!({})),
                });
            }
        } else if b.kind == "thinking" {
            let mut obj = serde_json::json!({
                "type": "thinking",
                "thinking": b.thinking.unwrap_or_default(),
            });
            if let Some(sig) = b.signature {
                obj["signature"] = serde_json::Value::String(sig);
            }
            thinking_blocks.push(obj);
        } else if b.kind == "redacted_thinking" {
            thinking_blocks.push(serde_json::json!({
                "type": "redacted_thinking",
                "data": b.data.unwrap_or_default(),
            }));
        }
    }
    (texts.join("\n"), tool_calls, thinking_blocks)
}

#[derive(Debug, Deserialize)]
struct AnthropicUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    #[serde(default)]
    cache_creation_input_tokens: Option<u64>,
    #[serde(default)]
    cache_read_input_tokens: Option<u64>,
}

impl AnthropicUsage {
    fn total_input_tokens(&self) -> Option<u64> {
        let base = self.input_tokens;
        let cache_create = self.cache_creation_input_tokens;
        let cache_read = self.cache_read_input_tokens;
        if base.is_none() && cache_create.is_none() && cache_read.is_none() {
            return None;
        }
        Some(
            base.unwrap_or(0)
                .saturating_add(cache_create.unwrap_or(0))
                .saturating_add(cache_read.unwrap_or(0)),
        )
    }
}

#[derive(Debug, Deserialize)]
struct AnthropicResponse {
    content: Vec<AnthropicContentBlock>,
    #[serde(default)]
    usage: Option<AnthropicUsage>,
    #[serde(default)]
    proposals: Vec<FileProposal>,
}

#[async_trait]
impl ProviderAdapter for SecondaryProvider {
    fn provider_name(&self) -> &str {
        SECONDARY_PROVIDER_NAME
    }

    fn max_context_chars(&self) -> usize {
        self.max_context_chars
    }

    async fn send(&self, request: &ProviderRequest) -> Result<ProviderResponse, ProviderError> {
        let estimated = request.estimated_chars();
        if estimated > self.max_context_chars {
            return Err(ProviderError::ContextLimitExceeded {
                estimated_chars: estimated,
                max_chars: self.max_context_chars,
            });
        }

        let payload = build_anthropic_payload(request, false);

        let url = format!("{}/messages", self.base_url);
        let mut attempt = 0u32;
        let resp = loop {
            let resp = self
                .client
                .post(&url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", ANTHROPIC_VERSION)
                .json(&payload)
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() {
                        ProviderError::Timeout
                    } else {
                        ProviderError::Http(format!("Gagal menghubungi penyedia kedua: {e}"))
                    }
                })?;
            if let Some(delay) = transient_retry_delay(resp.status(), resp.headers(), attempt) {
                attempt += 1;
                tokio::time::sleep(delay).await;
                continue;
            }
            break resp;
        };

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(ProviderError::Http(format!(
                "Autentikasi penyedia kedua ditolak (HTTP {})",
                status.as_u16()
            )));
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(rate_limit_error(resp.headers()));
        }
        if !status.is_success() {
            let snippet = read_http_error_snippet(resp).await;
            return Err(ProviderError::Http(format!(
                "Penyedia kedua mengembalikan HTTP {}{snippet}",
                status.as_u16()
            )));
        }

        let body: AnthropicResponse = resp.json().await.map_err(|e| {
            ProviderError::InvalidResponse(format!("JSON respons penyedia kedua tidak valid: {e}"))
        })?;

        let (text, native_tool_calls, thinking_blocks) = extract_anthropic_blocks(body.content);

        if text.is_empty() && native_tool_calls.is_empty() {
            return Err(ProviderError::InvalidResponse(
                "Respons penyedia kedua tidak memuat blok teks".into(),
            ));
        }

        let mut proposals = body.proposals;
        if proposals.is_empty() {
            proposals = extract_proposals(&text);
        }

        let usage = body
            .usage
            .map(|u| TokenUsage {
                input_tokens: u.total_input_tokens(),
                output_tokens: u.output_tokens,
            })
            .unwrap_or_default();

        let tool_calls = extract_mcp_tool_calls(&text);

        Ok(ProviderResponse {
            request_ref: request.request_ref.clone(),
            model_ref: request.model.as_id(),
            text,
            proposals,
            tool_calls,
            native_tool_calls,
            usage,
            thinking_blocks,
        })
    }

    async fn send_stream(
        &self,
        request: &ProviderRequest,
        delta_tx: tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<ProviderResponse, ProviderError> {
        let estimated = request.estimated_chars();
        if estimated > self.max_context_chars {
            return Err(ProviderError::ContextLimitExceeded {
                estimated_chars: estimated,
                max_chars: self.max_context_chars,
            });
        }

        let payload = build_anthropic_payload(request, true);

        let url = format!("{}/messages", self.base_url);
        let mut attempt = 0u32;
        let mut resp = loop {
            let resp = self
                .client
                .post(&url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", ANTHROPIC_VERSION)
                .header("Accept", "text/event-stream, application/json")
                .json(&payload)
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() {
                        ProviderError::Timeout
                    } else {
                        ProviderError::Http(format!("Gagal menghubungi penyedia kedua: {e}"))
                    }
                })?;
            if let Some(delay) = transient_retry_delay(resp.status(), resp.headers(), attempt) {
                attempt += 1;
                tokio::time::sleep(delay).await;
                continue;
            }
            break resp;
        };

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(ProviderError::Http(format!(
                "Autentikasi penyedia kedua ditolak (HTTP {})",
                status.as_u16()
            )));
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(rate_limit_error(resp.headers()));
        }
        if !status.is_success() {
            let snippet = read_http_error_snippet(resp).await;
            return Err(ProviderError::Http(format!(
                "Penyedia kedua mengembalikan HTTP {}{snippet}",
                status.as_u16()
            )));
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if content_type.contains("application/json") && !content_type.contains("event-stream") {
            let body: AnthropicResponse = resp.json().await.map_err(|e| {
                ProviderError::InvalidResponse(format!(
                    "JSON respons penyedia kedua tidak valid: {e}"
                ))
            })?;
            let (text, native_tool_calls, thinking_blocks) = extract_anthropic_blocks(body.content);
            if text.is_empty() && native_tool_calls.is_empty() {
                return Err(ProviderError::InvalidResponse(
                    "Respons penyedia kedua tidak memuat blok teks".into(),
                ));
            }
            if !text.is_empty() {
                let _ = delta_tx.send(text.clone());
            }
            let mut proposals = body.proposals;
            if proposals.is_empty() {
                proposals = extract_proposals(&text);
            }
            let tool_calls = extract_mcp_tool_calls(&text);
            let usage = body
                .usage
                .map(|u| TokenUsage {
                    input_tokens: u.total_input_tokens(),
                    output_tokens: u.output_tokens,
                })
                .unwrap_or_default();
            return Ok(ProviderResponse {
                request_ref: request.request_ref.clone(),
                model_ref: request.model.as_id(),
                text,
                proposals,
                tool_calls,
                native_tool_calls,
                usage,
                thinking_blocks,
            });
        }

        let mut full_text = String::new();
        let mut usage = TokenUsage::default();
        let mut tool_accums: std::collections::BTreeMap<usize, (String, String, String)> =
            std::collections::BTreeMap::new();
        let mut thinking_accums: std::collections::BTreeMap<usize, StreamThinkingBlock> =
            std::collections::BTreeMap::new();
        let mut accum_bytes: usize = 0;
        let mut raw_buf: Vec<u8> = Vec::new();
        let mut line_buf = String::new();

        while let Some(chunk) = resp.chunk().await.map_err(|e| {
            if e.is_timeout() {
                ProviderError::Timeout
            } else {
                ProviderError::Http(format!("Gagal membaca stream penyedia kedua: {e}"))
            }
        })? {
            if raw_buf.len().saturating_add(chunk.len()) > MAX_STREAM_BUFFER_BYTES {
                return Err(ProviderError::InvalidResponse(
                    "Buffer stream mentah penyedia kedua melebihi batas maksimum 16 MiB.".into(),
                ));
            }
            raw_buf.extend_from_slice(&chunk);
            append_utf8_stream_chunk(&mut raw_buf, &mut line_buf);
            if line_buf.len() > MAX_STREAM_BUFFER_BYTES {
                return Err(ProviderError::InvalidResponse(
                    "Buffer baris stream penyedia kedua melebihi batas maksimum 16 MiB.".into(),
                ));
            }

            while let Some(nl) = line_buf.find('\n') {
                let line = line_buf[..nl].trim_end_matches('\r').trim().to_string();
                line_buf.drain(..=nl);
                process_anthropic_sse_line(
                    &line,
                    &mut full_text,
                    &mut usage,
                    &mut tool_accums,
                    &mut thinking_accums,
                    &mut accum_bytes,
                    &delta_tx,
                )?;
            }
        }

        let tail = line_buf.trim().to_string();
        if !tail.is_empty() {
            process_anthropic_sse_line(
                &tail,
                &mut full_text,
                &mut usage,
                &mut tool_accums,
                &mut thinking_accums,
                &mut accum_bytes,
                &delta_tx,
            )?;
        }

        let mut native_tool_calls = Vec::new();
        for (idx, (id, name, raw_json)) in tool_accums
            .into_iter()
            .filter(|(_, (_, name, _))| !name.trim().is_empty())
        {
            let args = if raw_json.trim().is_empty() {
                serde_json::json!({})
            } else {
                serde_json::from_str(&raw_json).map_err(|e| {
                    ProviderError::InvalidResponse(format!(
                        "Argumen JSON tool '{name}' tidak valid: {e}"
                    ))
                })?
            };
            native_tool_calls.push(ToolCall {
                id: if id.is_empty() {
                    format!("toolu_{idx}_{name}")
                } else {
                    id
                },
                name,
                arguments: args,
            });
        }

        let thinking_blocks: Vec<serde_json::Value> = thinking_accums
            .into_values()
            .filter_map(|blk| match blk {
                StreamThinkingBlock::Thinking {
                    thinking,
                    signature,
                } => {
                    if thinking.is_empty() && signature.is_empty() {
                        return None;
                    }
                    let mut obj = serde_json::json!({
                        "type": "thinking",
                        "thinking": thinking,
                    });
                    if !signature.is_empty() {
                        obj["signature"] = serde_json::Value::String(signature);
                    }
                    Some(obj)
                }
                StreamThinkingBlock::Redacted(v) => Some(v),
            })
            .collect();

        if full_text.is_empty() && native_tool_calls.is_empty() {
            return Err(ProviderError::InvalidResponse(
                "Stream penyedia kedua selesai tanpa teks atau pemanggilan tool.".into(),
            ));
        }

        let proposals = extract_proposals(&full_text);
        let tool_calls = extract_mcp_tool_calls(&full_text);

        Ok(ProviderResponse {
            request_ref: request.request_ref.clone(),
            model_ref: request.model.as_id(),
            text: full_text,
            proposals,
            tool_calls,
            native_tool_calls,
            usage,
            thinking_blocks,
        })
    }
}

enum StreamThinkingBlock {
    Thinking { thinking: String, signature: String },
    Redacted(serde_json::Value),
}

#[allow(clippy::too_many_arguments)]
fn process_anthropic_sse_line(
    line: &str,
    full_text: &mut String,
    usage: &mut TokenUsage,
    tool_accums: &mut std::collections::BTreeMap<usize, (String, String, String)>,
    thinking_accums: &mut std::collections::BTreeMap<usize, StreamThinkingBlock>,
    accum_bytes: &mut usize,
    delta_tx: &tokio::sync::mpsc::UnboundedSender<String>,
) -> Result<(), ProviderError> {
    let Some(data) = line.strip_prefix("data:") else {
        return Ok(());
    };
    let payload = data.trim();
    if payload.is_empty() {
        return Ok(());
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) else {
        return Ok(());
    };
    match val.get("type").and_then(|v| v.as_str()) {
        Some("error") => {
            let msg = val
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("Error stream Anthropic");
            return Err(ProviderError::Http(format!(
                "Error stream penyedia kedua: {msg}"
            )));
        }
        Some("message_start") => {
            let base = val
                .pointer("/message/usage/input_tokens")
                .and_then(|v| v.as_u64());
            let cc = val
                .pointer("/message/usage/cache_creation_input_tokens")
                .and_then(|v| v.as_u64());
            let cr = val
                .pointer("/message/usage/cache_read_input_tokens")
                .and_then(|v| v.as_u64());
            if base.is_some() || cc.is_some() || cr.is_some() {
                usage.input_tokens = Some(
                    base.unwrap_or(0)
                        .saturating_add(cc.unwrap_or(0))
                        .saturating_add(cr.unwrap_or(0)),
                );
            }
        }
        Some("content_block_start") => {
            let idx = val.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            if idx >= MAX_STREAM_TOOL_INDEX {
                return Ok(());
            }
            let block_type = val.pointer("/content_block/type").and_then(|v| v.as_str());
            if block_type == Some("tool_use") {
                let id = val
                    .pointer("/content_block/id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let name = val
                    .pointer("/content_block/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                *accum_bytes = accum_bytes
                    .saturating_add(id.len())
                    .saturating_add(name.len());
                if *accum_bytes > MAX_STREAM_BUFFER_BYTES {
                    return Err(ProviderError::InvalidResponse(
                        "Buffer tool/thinking stream penyedia kedua melebihi batas maksimum 16 MiB."
                            .into(),
                    ));
                }
                tool_accums.insert(idx, (id, name, String::new()));
            } else if block_type == Some("thinking") {
                thinking_accums.insert(
                    idx,
                    StreamThinkingBlock::Thinking {
                        thinking: String::new(),
                        signature: String::new(),
                    },
                );
            } else if block_type == Some("redacted_thinking") {
                if let Some(d) = val.pointer("/content_block/data").and_then(|v| v.as_str()) {
                    *accum_bytes = accum_bytes.saturating_add(d.len());
                    if *accum_bytes > MAX_STREAM_BUFFER_BYTES {
                        return Err(ProviderError::InvalidResponse(
                            "Buffer tool/thinking stream penyedia kedua melebihi batas maksimum 16 MiB."
                                .into(),
                        ));
                    }
                    thinking_accums.insert(
                        idx,
                        StreamThinkingBlock::Redacted(serde_json::json!({
                            "type": "redacted_thinking",
                            "data": d,
                        })),
                    );
                }
            }
        }
        Some("content_block_delta") => {
            let idx = val.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let delta_type = val.pointer("/delta/type").and_then(|v| v.as_str());
            if delta_type == Some("text_delta") {
                if let Some(txt) = val.pointer("/delta/text").and_then(|v| v.as_str()) {
                    if !txt.is_empty() {
                        if full_text.len().saturating_add(txt.len()) > MAX_STREAM_BUFFER_BYTES {
                            return Err(ProviderError::InvalidResponse(
                                "Respons teks stream penyedia kedua melebihi batas maksimum 16 MiB."
                                    .into(),
                            ));
                        }
                        full_text.push_str(txt);
                        let _ = delta_tx.send(txt.to_string());
                    }
                }
            } else if idx >= MAX_STREAM_TOOL_INDEX {
                return Ok(());
            } else if delta_type == Some("input_json_delta") {
                if let Some(part) = val.pointer("/delta/partial_json").and_then(|v| v.as_str()) {
                    if let Some(entry) = tool_accums.get_mut(&idx) {
                        *accum_bytes = accum_bytes.saturating_add(part.len());
                        if *accum_bytes > MAX_STREAM_BUFFER_BYTES {
                            return Err(ProviderError::InvalidResponse(
                                "Buffer tool/thinking stream penyedia kedua melebihi batas maksimum 16 MiB."
                                    .into(),
                            ));
                        }
                        entry.2.push_str(part);
                        let _ = delta_tx.send(String::new());
                    }
                }
            } else if delta_type == Some("thinking_delta") {
                if let Some(t) = val.pointer("/delta/thinking").and_then(|v| v.as_str()) {
                    if let Some(StreamThinkingBlock::Thinking { thinking, .. }) =
                        thinking_accums.get_mut(&idx)
                    {
                        *accum_bytes = accum_bytes.saturating_add(t.len());
                        if *accum_bytes > MAX_STREAM_BUFFER_BYTES {
                            return Err(ProviderError::InvalidResponse(
                                "Buffer tool/thinking stream penyedia kedua melebihi batas maksimum 16 MiB."
                                    .into(),
                            ));
                        }
                        thinking.push_str(t);
                        let _ = delta_tx.send(String::new());
                    }
                }
            } else if delta_type == Some("signature_delta") {
                if let Some(sig) = val.pointer("/delta/signature").and_then(|v| v.as_str()) {
                    if let Some(StreamThinkingBlock::Thinking { signature, .. }) =
                        thinking_accums.get_mut(&idx)
                    {
                        *accum_bytes = accum_bytes.saturating_add(sig.len());
                        if *accum_bytes > MAX_STREAM_BUFFER_BYTES {
                            return Err(ProviderError::InvalidResponse(
                                "Buffer tool/thinking stream penyedia kedua melebihi batas maksimum 16 MiB."
                                    .into(),
                            ));
                        }
                        signature.push_str(sig);
                    }
                }
            }
        }
        Some("message_delta") => {
            if let Some(out) = val.pointer("/usage/output_tokens").and_then(|v| v.as_u64()) {
                usage.output_tokens = Some(out);
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{Message, ModelRef, ToolDefinition};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn maps_neutral_history_to_anthropic_payload() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/messages"))
            .and(header("x-api-key", "ant-secret"))
            .and(header("anthropic-version", ANTHROPIC_VERSION))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "content": [{ "type": "text", "text": "Lanjutan dari Claude." }],
                "usage": { "input_tokens": 210, "output_tokens": 60 }
            })))
            .mount(&server)
            .await;

        let adapter = SecondaryProvider::with_config("ant-secret", server.uri(), 50_000).unwrap();
        let req = ProviderRequest {
            request_ref: "req-2".into(),
            model: ModelRef::new("anthropic", "claude-sonnet-4-0"),
            history: vec![
                Message::user("Tugas awal", vec![]),
                Message::assistant("Jawaban pertama", vec![], "openai:gpt-4o-mini"),
                Message::user("Lanjutkan dengan perbaikan", vec![]),
            ],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };

        let res = adapter.send(&req).await.expect("response");
        assert_eq!(res.text, "Lanjutan dari Claude.");
        assert_eq!(res.usage.input_tokens, Some(210));
        assert_eq!(res.usage.output_tokens, Some(60));
    }

    #[tokio::test]
    async fn maps_effort_to_anthropic_thinking_and_streams_sse() {
        let server = MockServer::start().await;
        let sse = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":50}}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Siap \"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Claude!\"}}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":14}}\n\n"
        );
        Mock::given(method("POST"))
            .and(path("/messages"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse),
            )
            .mount(&server)
            .await;

        let adapter = SecondaryProvider::with_config("ant-key", server.uri(), 50_000).unwrap();
        let req = ProviderRequest {
            request_ref: "req-ant-stream".into(),
            model: ModelRef::new("anthropic", "claude-sonnet-4-0"),
            history: vec![Message::user("uji", vec![])],
            context_files: vec![],
            reasoning_effort: Some(ReasoningEffort::High),
            system_preamble: None,
            tools: vec![],
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let res = adapter.send_stream(&req, tx).await.unwrap();
        assert_eq!(res.text, "Siap Claude!");
        assert_eq!(res.usage.input_tokens, Some(50));
        assert_eq!(res.usage.output_tokens, Some(14));

        let received = server.received_requests().await.unwrap();
        let sent: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
        assert_eq!(sent["thinking"]["type"], "enabled");
        assert_eq!(sent["thinking"]["budget_tokens"], 8192);
        assert_eq!(sent["stream"], true);

        let mut chunks = Vec::new();
        while let Ok(c) = rx.try_recv() {
            chunks.push(c);
        }
        assert_eq!(chunks, vec!["Siap ", "Claude!"]);
    }

    #[tokio::test]
    async fn parses_anthropic_tool_use_and_sends_tool_result() {
        let server = MockServer::start().await;
        let sse = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":40}}}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_01\",\"name\":\"list_files\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"path\\\":\\\".\\\"}\"}}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":12}}\n\n"
        );
        Mock::given(method("POST"))
            .and(path("/messages"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse),
            )
            .mount(&server)
            .await;

        let adapter = SecondaryProvider::with_config("ant-key", server.uri(), 50_000).unwrap();
        let tools = vec![ToolDefinition {
            name: "list_files".into(),
            description: "List project files".into(),
            parameters: serde_json::json!({"type": "object"}),
        }];
        let req1 = ProviderRequest {
            request_ref: "req-t1".into(),
            model: ModelRef::new("anthropic", "claude-sonnet-4-0"),
            history: vec![Message::user("Cek file", vec![])],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: tools.clone(),
        };
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let res = adapter.send_stream(&req1, tx).await.unwrap();
        assert_eq!(res.native_tool_calls.len(), 1);
        assert_eq!(res.native_tool_calls[0].id, "toolu_01");
        assert_eq!(res.native_tool_calls[0].name, "list_files");
        assert_eq!(res.native_tool_calls[0].arguments["path"], ".");

        let req2 = ProviderRequest {
            request_ref: "req-t2".into(),
            model: ModelRef::new("anthropic", "claude-sonnet-4-0"),
            history: vec![
                Message::user("Cek file", vec![]),
                Message::assistant_with_tools(
                    "",
                    res.native_tool_calls,
                    vec![],
                    "anthropic:claude-3-5-sonnet",
                ),
                Message::tool_result("toolu_01", "list_files", "main.rs\nCargo.toml"),
            ],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools,
        };
        let (tx2, _) = tokio::sync::mpsc::unbounded_channel();
        let _ = adapter.send_stream(&req2, tx2).await.unwrap();

        let received = server.received_requests().await.unwrap();
        let sent2: serde_json::Value = serde_json::from_slice(&received[1].body).unwrap();
        assert_eq!(sent2["tools"][0]["name"], "list_files");
        assert_eq!(sent2["messages"][1]["content"][0]["type"], "tool_use");
        assert_eq!(sent2["messages"][2]["role"], "user");
        assert_eq!(sent2["messages"][2]["content"][0]["type"], "tool_result");
        assert_eq!(
            sent2["messages"][2]["content"][0]["tool_use_id"],
            "toolu_01"
        );
    }

    #[tokio::test]
    async fn merges_parallel_tool_results_and_counts_cache_tokens_and_trailing_sse() {
        let server = MockServer::start().await;
        // No trailing newline on message_delta!
        let sse = concat!(
            "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10,\"cache_creation_input_tokens\":20,\"cache_read_input_tokens\":30}}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"OK\"}}\n\n",
            "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":7}}"
        );
        Mock::given(method("POST"))
            .and(path("/messages"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse),
            )
            .mount(&server)
            .await;

        let adapter = SecondaryProvider::with_config("ant-key", server.uri(), 50_000).unwrap();
        let req = ProviderRequest {
            request_ref: "req-merge".into(),
            model: ModelRef::new("anthropic", "claude-sonnet-4"),
            history: vec![
                Message::user("Cek 2 file", vec![]),
                Message::assistant_with_tools(
                    "",
                    vec![
                        ToolCall {
                            id: "t1".into(),
                            name: "read_file".into(),
                            arguments: serde_json::json!({"path": "a.rs"}),
                        },
                        ToolCall {
                            id: "t2".into(),
                            name: "read_file".into(),
                            arguments: serde_json::json!({"path": "b.rs"}),
                        },
                    ],
                    vec![],
                    "anthropic:claude-sonnet-4",
                ),
                Message::tool_result("t1", "read_file", "a"),
                Message::tool_result("t2", "read_file", "b"),
            ],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let res = adapter.send_stream(&req, tx).await.unwrap();
        assert_eq!(res.usage.input_tokens, Some(60));
        assert_eq!(res.usage.output_tokens, Some(7));

        let received = server.received_requests().await.unwrap();
        let sent: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
        let msgs = sent["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[2]["role"], "user");
        assert_eq!(msgs[2]["content"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn skips_thinking_on_claude_35_preserves_redacted_order_and_merges_assistant() {
        assert!(
            anthropic_thinking_for("claude-3-5-sonnet-20241022", Some(ReasoningEffort::High))
                .1
                .is_none()
        );
        assert!(
            anthropic_thinking_for("claude-sonnet-4-0", Some(ReasoningEffort::High))
                .1
                .is_some()
        );

        let server = MockServer::start().await;
        let sse = concat!(
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"redacted_thinking\",\"data\":\"enc0\"}}\n\n",
            "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"thinking\"}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"step1\"}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig1\"}}\n\n",
            "data: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"text_delta\",\"text\":\"OK\"}}\n\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        Mock::given(method("POST"))
            .and(path("/messages"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse),
            )
            .mount(&server)
            .await;

        let adapter = SecondaryProvider::with_config("ant-key", server.uri(), 50_000).unwrap();
        let req = ProviderRequest {
            request_ref: "req-ord".into(),
            model: ModelRef::new("anthropic", "claude-3-5-sonnet-20241022"),
            history: vec![
                Message::user("hi", vec![]),
                Message::assistant("a1", vec![], "anthropic:claude-3-5-sonnet-20241022"),
                Message::assistant("a2", vec![], "anthropic:claude-3-5-sonnet-20241022"),
                Message::user("next", vec![]),
            ],
            context_files: vec![],
            reasoning_effort: Some(ReasoningEffort::High),
            system_preamble: None,
            tools: vec![],
        };
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let res = adapter.send_stream(&req, tx).await.unwrap();
        assert_eq!(res.thinking_blocks.len(), 2);
        assert_eq!(res.thinking_blocks[0]["type"], "redacted_thinking");
        assert_eq!(res.thinking_blocks[1]["type"], "thinking");

        let received = server.received_requests().await.unwrap();
        let sent: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
        assert!(sent.get("thinking").is_none());
        let msgs = sent["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[1]["role"], "assistant");
        assert_eq!(msgs[1]["content"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn excludes_legacy_claude_thinking_and_rejects_empty_stream_and_json_fallback() {
        for legacy in [
            "claude-3-sonnet-20240229",
            "claude-3.5-sonnet-20241022",
            "claude-instant-1.2",
        ] {
            assert!(
                anthropic_thinking_for(legacy, Some(ReasoningEffort::High))
                    .1
                    .is_none(),
                "expected thinking disabled for {legacy}"
            );
        }

        let sse_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/messages"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string("data: {\"type\":\"message_stop\"}\n\n"),
            )
            .mount(&sse_server)
            .await;
        let adapter = SecondaryProvider::with_config("ant-key", sse_server.uri(), 50_000).unwrap();
        let req = ProviderRequest {
            request_ref: "req-empty-sse".into(),
            model: ModelRef::new("anthropic", "claude-sonnet-4-0"),
            history: vec![Message::user("hi", vec![])],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        assert!(matches!(
            adapter.send_stream(&req, tx).await.unwrap_err(),
            ProviderError::InvalidResponse(_)
        ));

        let json_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/messages"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "content": [] })),
            )
            .mount(&json_server)
            .await;
        let adapter_json =
            SecondaryProvider::with_config("ant-key", json_server.uri(), 50_000).unwrap();
        let (tx2, _) = tokio::sync::mpsc::unbounded_channel();
        assert!(matches!(
            adapter_json.send_stream(&req, tx2).await.unwrap_err(),
            ProviderError::InvalidResponse(_)
        ));

        // Oversized index (>= 64) is ignored and cumulative tool/thinking bytes are capped at 16 MiB
        let mut full_text = String::new();
        let mut usage = TokenUsage::default();
        let mut tool_accums = std::collections::BTreeMap::new();
        let mut thinking_accums = std::collections::BTreeMap::new();
        let mut accum_bytes = 0usize;
        let (tx3, _) = tokio::sync::mpsc::unbounded_channel();
        process_anthropic_sse_line(
            r#"data: {"type":"content_block_start","index":999,"content_block":{"type":"tool_use","id":"t1","name":"read_file"}}"#,
            &mut full_text,
            &mut usage,
            &mut tool_accums,
            &mut thinking_accums,
            &mut accum_bytes,
            &tx3,
        )
        .unwrap();
        assert!(tool_accums.is_empty());

        accum_bytes = MAX_STREAM_BUFFER_BYTES;
        let cap_err = process_anthropic_sse_line(
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t1","name":"read_file"}}"#,
            &mut full_text,
            &mut usage,
            &mut tool_accums,
            &mut thinking_accums,
            &mut accum_bytes,
            &tx3,
        )
        .unwrap_err();
        assert!(matches!(cap_err, ProviderError::InvalidResponse(_)));
    }
}
