use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::provider::{
    append_utf8_stream_chunk, extract_mcp_tool_calls, extract_proposals, read_http_error_snippet,
    FileProposal, Message, ProviderAdapter, ProviderError, ProviderRequest, ProviderResponse, Role,
    TokenUsage, ToolCall, ToolDefinition,
};

pub const PRIMARY_PROVIDER_NAME: &str = "openai";
const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
const MAX_STREAM_BUFFER_BYTES: usize = 16 * 1024 * 1024;

/// Primary provider adapter (OpenAI Chat Completions compatible).
/// API keys are read from environment variables and redacted from Debug output.
pub struct PrimaryProvider {
    provider_name: String,
    client: Client,
    base_url: String,
    api_key: String,
    max_context_chars: usize,
}

impl fmt::Debug for PrimaryProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrimaryProvider")
            .field("provider_name", &self.provider_name)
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

impl PrimaryProvider {
    /// Builds the adapter using `HARNESS_OPENAI_API_KEY` or `OPENAI_API_KEY` from the environment.
    pub fn from_env() -> Result<Self, ProviderError> {
        let api_key = first_non_empty_env(&["HARNESS_OPENAI_API_KEY", "OPENAI_API_KEY"])
            .ok_or_else(|| ProviderError::MissingCredentials {
                provider: PRIMARY_PROVIDER_NAME.to_string(),
                env_var: "OPENAI_API_KEY".to_string(),
                guidance: "Atur env OPENAI_API_KEY (atau HARNESS_OPENAI_API_KEY) sebelum mengirim. Draf tugas Anda tetap tersimpan.".to_string(),
            })?;

        let base_url = first_non_empty_env(&["HARNESS_OPENAI_BASE_URL"])
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());

        Self::with_config(api_key, base_url, 120_000)
    }

    pub fn with_config(
        api_key: impl Into<String>,
        base_url: impl Into<String>,
        max_context_chars: usize,
    ) -> Result<Self, ProviderError> {
        Self::with_named_config(PRIMARY_PROVIDER_NAME, api_key, base_url, max_context_chars)
    }

    pub fn with_named_config(
        provider_name: impl Into<String>,
        api_key: impl Into<String>,
        base_url: impl Into<String>,
        max_context_chars: usize,
    ) -> Result<Self, ProviderError> {
        let provider_name = provider_name.into();
        let api_key = api_key.into();
        if api_key.trim().is_empty() {
            return Err(ProviderError::MissingCredentials {
                provider: provider_name,
                env_var: "OPENAI_API_KEY".to_string(),
                guidance: "Atur API key penyedia melalui F5 /connect atau `harness auth login` atau environment variable sebelum mengirim.".to_string(),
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
            provider_name,
            client,
            base_url,
            api_key,
            max_context_chars,
        })
    }
}

#[derive(Debug, Serialize)]
struct ChatMessagePayload {
    role: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<OpenAiToolCallWire>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct OpenAiToolCallWire {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    function: OpenAiToolCallFunction,
}

#[derive(Debug, Serialize, Deserialize)]
struct OpenAiToolCallFunction {
    name: String,
    arguments: String,
}

#[derive(Debug, Serialize)]
struct OpenAiToolDef<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    function: &'a ToolDefinition,
}

#[derive(Debug, Serialize)]
struct StreamOptions {
    include_usage: bool,
}

#[derive(Debug, Serialize)]
struct ChatCompletionRequest<'a> {
    model: String,
    messages: Vec<ChatMessagePayload>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<OpenAiToolDef<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
struct ChatStreamChunk {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    choices: Vec<ChatStreamChoice>,
    #[serde(default)]
    usage: Option<OpenAiUsage>,
}

#[derive(Debug, Deserialize)]
struct ChatStreamChoice {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    delta: ChatStreamDelta,
}

#[derive(Debug, Default, Deserialize)]
struct ChatStreamDelta {
    #[serde(default)]
    content: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    tool_calls: Vec<ChatStreamToolCallDelta>,
}

#[derive(Debug, Default, Deserialize)]
struct ChatStreamToolCallDelta {
    #[serde(default)]
    index: usize,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    function: Option<ChatStreamFunctionDelta>,
}

#[derive(Debug, Default, Deserialize)]
struct ChatStreamFunctionDelta {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arguments: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
    #[serde(default)]
    usage: Option<OpenAiUsage>,
    #[serde(default)]
    proposals: Vec<FileProposal>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Debug, Deserialize)]
struct ChatChoiceMessage {
    content: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    tool_calls: Vec<OpenAiToolCallWire>,
}

#[derive(Debug, Deserialize)]
struct OpenAiUsage {
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
}

#[derive(Default)]
struct StreamToolAccum {
    id: String,
    name: String,
    arguments: String,
}

fn build_openai_payload(request: &ProviderRequest, stream: bool) -> ChatCompletionRequest<'_> {
    let mut messages = Vec::with_capacity(request.history.len() + 1);
    if let Some(ctx_block) = request.render_context_block() {
        messages.push(ChatMessagePayload {
            role: Role::System.as_str(),
            content: Some(ctx_block),
            tool_calls: None,
            tool_call_id: None,
        });
    }
    for msg in &request.history {
        messages.push(message_to_openai(msg));
    }
    let tools = if request.tools.is_empty() {
        None
    } else {
        Some(
            request
                .tools
                .iter()
                .map(|t| OpenAiToolDef {
                    kind: "function",
                    function: t,
                })
                .collect(),
        )
    };
    let tool_choice = tools.as_ref().map(|_| "auto");
    ChatCompletionRequest {
        model: request.model.model.clone(),
        messages,
        reasoning_effort: request
            .reasoning_effort
            .map(|e| e.as_wire_str().to_string()),
        tools,
        tool_choice,
        stream: if stream { Some(true) } else { None },
        stream_options: if stream {
            Some(StreamOptions {
                include_usage: true,
            })
        } else {
            None
        },
    }
}

fn message_to_openai(msg: &Message) -> ChatMessagePayload {
    if msg.role == Role::Assistant && !msg.tool_calls.is_empty() {
        let wire_calls = msg
            .tool_calls
            .iter()
            .map(|tc| OpenAiToolCallWire {
                id: tc.id.clone(),
                kind: "function".to_string(),
                function: OpenAiToolCallFunction {
                    name: tc.name.clone(),
                    arguments: tc.arguments.to_string(),
                },
            })
            .collect();
        ChatMessagePayload {
            role: Role::Assistant.as_str(),
            content: if msg.text.is_empty() {
                None
            } else {
                Some(msg.text.clone())
            },
            tool_calls: Some(wire_calls),
            tool_call_id: None,
        }
    } else if msg.role == Role::Tool {
        ChatMessagePayload {
            role: Role::Tool.as_str(),
            content: Some(msg.text.clone()),
            tool_calls: None,
            tool_call_id: msg.tool_call_id.clone(),
        }
    } else {
        ChatMessagePayload {
            role: msg.role.as_str(),
            content: Some(msg.text.clone()),
            tool_calls: None,
            tool_call_id: None,
        }
    }
}

fn parse_wire_tool_calls(raw: Vec<OpenAiToolCallWire>) -> Result<Vec<ToolCall>, ProviderError> {
    let mut out = Vec::new();
    for (idx, tc) in raw.into_iter().enumerate() {
        if tc.function.name.trim().is_empty() {
            continue;
        }
        let args = if tc.function.arguments.trim().is_empty() {
            serde_json::json!({})
        } else {
            serde_json::from_str(&tc.function.arguments).map_err(|e| {
                ProviderError::InvalidResponse(format!(
                    "Argumen JSON tool '{}' tidak valid: {e}",
                    tc.function.name
                ))
            })?
        };
        out.push(ToolCall {
            id: if tc.id.is_empty() {
                format!("call_{idx}_{}", tc.function.name)
            } else {
                tc.id
            },
            name: tc.function.name,
            arguments: args,
        });
    }
    Ok(out)
}

fn apply_stream_tool_deltas(
    accum: &mut Vec<StreamToolAccum>,
    deltas: Vec<ChatStreamToolCallDelta>,
    total_bytes: &mut usize,
) -> Result<(), ProviderError> {
    const MAX_STREAM_TOOL_INDEX: usize = 64;
    for d in deltas {
        if d.index >= MAX_STREAM_TOOL_INDEX {
            continue;
        }
        if d.index >= accum.len() {
            accum.resize_with(d.index + 1, StreamToolAccum::default);
        }
        let slot = &mut accum[d.index];
        if let Some(id) = d.id {
            if !id.is_empty() {
                *total_bytes = total_bytes
                    .saturating_sub(slot.id.len())
                    .saturating_add(id.len());
                if *total_bytes > MAX_STREAM_BUFFER_BYTES {
                    return Err(ProviderError::InvalidResponse(
                        "Buffer argumen tool stream penyedia utama melebihi batas maksimum 16 MiB."
                            .into(),
                    ));
                }
                slot.id = id;
            }
        }
        if let Some(func) = d.function {
            if let Some(name) = func.name {
                *total_bytes = total_bytes.saturating_add(name.len());
                if *total_bytes > MAX_STREAM_BUFFER_BYTES {
                    return Err(ProviderError::InvalidResponse(
                        "Buffer argumen tool stream penyedia utama melebihi batas maksimum 16 MiB."
                            .into(),
                    ));
                }
                slot.name.push_str(&name);
            }
            if let Some(args) = func.arguments {
                *total_bytes = total_bytes.saturating_add(args.len());
                if *total_bytes > MAX_STREAM_BUFFER_BYTES {
                    return Err(ProviderError::InvalidResponse(
                        "Buffer argumen tool stream penyedia utama melebihi batas maksimum 16 MiB."
                            .into(),
                    ));
                }
                slot.arguments.push_str(&args);
            }
        }
    }
    Ok(())
}

fn extract_stream_error(payload: &str) -> Option<String> {
    let val = serde_json::from_str::<serde_json::Value>(payload).ok()?;
    let err = val.get("error").filter(|v| !v.is_null())?;
    let msg = err
        .get("message")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| err.to_string());
    Some(msg)
}

fn rate_limit_error(headers: &reqwest::header::HeaderMap) -> ProviderError {
    let retry_after = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match retry_after {
        Some(val) if val.parse::<u64>().is_ok() => ProviderError::Http(format!(
            "Batas laju penyedia utama tercapai (HTTP 429). Coba lagi setelah {val} detik atau ganti model dengan /models."
        )),
        Some(val) => ProviderError::Http(format!(
            "Batas laju penyedia utama tercapai (HTTP 429, Retry-After: {val}). Coba lagi nanti atau ganti model dengan /models."
        )),
        None => ProviderError::Http(
            "Batas laju penyedia utama tercapai (HTTP 429). Coba lagi beberapa saat atau ganti model dengan /models."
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

#[async_trait]
impl ProviderAdapter for PrimaryProvider {
    fn provider_name(&self) -> &str {
        &self.provider_name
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

        let payload = build_openai_payload(request, false);

        let url = format!("{}/chat/completions", self.base_url);
        let mut attempt = 0u32;
        let resp = loop {
            let resp = self
                .client
                .post(&url)
                .bearer_auth(&self.api_key)
                .json(&payload)
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() {
                        ProviderError::Timeout
                    } else {
                        ProviderError::Http(format!("Gagal menghubungi penyedia utama: {e}"))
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
                "Autentikasi penyedia utama ditolak (HTTP {})",
                status.as_u16()
            )));
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(rate_limit_error(resp.headers()));
        }
        if !status.is_success() {
            let snippet = read_http_error_snippet(resp).await;
            return Err(ProviderError::Http(format!(
                "Penyedia utama mengembalikan HTTP {}{snippet}",
                status.as_u16()
            )));
        }

        let body: ChatCompletionResponse = resp.json().await.map_err(|e| {
            ProviderError::InvalidResponse(format!("JSON respons tidak valid: {e}"))
        })?;

        let first = body.choices.into_iter().next().ok_or_else(|| {
            ProviderError::InvalidResponse("Respons tidak memuat choices[0]".into())
        })?;
        let native_tool_calls = parse_wire_tool_calls(first.message.tool_calls)?;
        let text = match first.message.content {
            Some(c) => c,
            None if !native_tool_calls.is_empty() => String::new(),
            None => {
                return Err(ProviderError::InvalidResponse(
                    "Respons tidak memuat choices[0].message.content".into(),
                ));
            }
        };

        let mut proposals = body.proposals;
        if proposals.is_empty() {
            proposals = extract_proposals(&text);
        }

        let usage = body
            .usage
            .map(|u| TokenUsage {
                input_tokens: u.prompt_tokens,
                output_tokens: u.completion_tokens,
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
            thinking_blocks: Vec::new(),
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

        let payload = build_openai_payload(request, true);

        let url = format!("{}/chat/completions", self.base_url);
        let mut attempt = 0u32;
        let mut resp = loop {
            let resp = self
                .client
                .post(&url)
                .bearer_auth(&self.api_key)
                .header("Accept", "text/event-stream, application/json")
                .json(&payload)
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() {
                        ProviderError::Timeout
                    } else {
                        ProviderError::Http(format!("Gagal menghubungi penyedia utama: {e}"))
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
                "Autentikasi penyedia utama ditolak (HTTP {})",
                status.as_u16()
            )));
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(rate_limit_error(resp.headers()));
        }
        if !status.is_success() {
            let snippet = read_http_error_snippet(resp).await;
            return Err(ProviderError::Http(format!(
                "Penyedia utama mengembalikan HTTP {}{snippet}",
                status.as_u16()
            )));
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        // Fallback if a provider ignores `stream: true` and replies with plain JSON.
        if content_type.contains("application/json") && !content_type.contains("event-stream") {
            let body: ChatCompletionResponse = resp.json().await.map_err(|e| {
                ProviderError::InvalidResponse(format!("JSON respons tidak valid: {e}"))
            })?;
            let first = body.choices.into_iter().next().ok_or_else(|| {
                ProviderError::InvalidResponse("Respons tidak memuat choices[0]".into())
            })?;
            let native_tool_calls = parse_wire_tool_calls(first.message.tool_calls)?;
            let text = match first.message.content {
                Some(c) => c,
                None if !native_tool_calls.is_empty() => String::new(),
                None => {
                    return Err(ProviderError::InvalidResponse(
                        "Respons tidak memuat choices[0].message.content".into(),
                    ));
                }
            };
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
                    input_tokens: u.prompt_tokens,
                    output_tokens: u.completion_tokens,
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
                thinking_blocks: Vec::new(),
            });
        }

        let mut full_text = String::new();
        let mut usage = TokenUsage::default();
        let mut tool_accums: Vec<StreamToolAccum> = Vec::new();
        let mut tool_accum_bytes: usize = 0;
        let mut raw_buf: Vec<u8> = Vec::new();
        let mut line_buf = String::new();

        while let Some(chunk) = resp.chunk().await.map_err(|e| {
            if e.is_timeout() {
                ProviderError::Timeout
            } else {
                ProviderError::Http(format!("Gagal membaca stream penyedia utama: {e}"))
            }
        })? {
            if raw_buf.len().saturating_add(chunk.len()) > MAX_STREAM_BUFFER_BYTES {
                return Err(ProviderError::InvalidResponse(
                    "Buffer stream mentah penyedia utama melebihi batas maksimum 16 MiB.".into(),
                ));
            }
            raw_buf.extend_from_slice(&chunk);
            append_utf8_stream_chunk(&mut raw_buf, &mut line_buf);
            if line_buf.len() > MAX_STREAM_BUFFER_BYTES {
                return Err(ProviderError::InvalidResponse(
                    "Buffer baris stream penyedia utama melebihi batas maksimum 16 MiB.".into(),
                ));
            }

            let mut stream_done = false;
            while let Some(nl) = line_buf.find('\n') {
                let line = line_buf[..nl].trim_end_matches('\r').trim().to_string();
                line_buf.drain(..=nl);
                if let Some(data) = line.strip_prefix("data:") {
                    let payload = data.trim();
                    if payload == "[DONE]" {
                        stream_done = true;
                        break;
                    }
                    if payload.is_empty() {
                        continue;
                    }
                    if let Some(err_msg) = extract_stream_error(payload) {
                        return Err(ProviderError::Http(format!(
                            "Error stream penyedia utama: {err_msg}"
                        )));
                    }
                    if let Ok(evt) = serde_json::from_str::<ChatStreamChunk>(payload) {
                        if let Some(u) = evt.usage {
                            if u.prompt_tokens.is_some() {
                                usage.input_tokens = u.prompt_tokens;
                            }
                            if u.completion_tokens.is_some() {
                                usage.output_tokens = u.completion_tokens;
                            }
                        }
                        if let Some(choice) = evt.choices.into_iter().next() {
                            if !choice.delta.tool_calls.is_empty() {
                                apply_stream_tool_deltas(
                                    &mut tool_accums,
                                    choice.delta.tool_calls,
                                    &mut tool_accum_bytes,
                                )?;
                                let _ = delta_tx.send(String::new());
                            }
                            if let Some(delta) = choice.delta.content {
                                if !delta.is_empty() {
                                    if full_text.len().saturating_add(delta.len())
                                        > MAX_STREAM_BUFFER_BYTES
                                    {
                                        return Err(ProviderError::InvalidResponse(
                                            "Respons teks stream penyedia utama melebihi batas maksimum 16 MiB."
                                                .into(),
                                        ));
                                    }
                                    full_text.push_str(&delta);
                                    let _ = delta_tx.send(delta);
                                }
                            }
                        }
                    }
                }
            }
            if stream_done {
                break;
            }
        }

        // Handle any trailing line without newline.
        let tail = line_buf.trim();
        if let Some(data) = tail.strip_prefix("data:") {
            let payload = data.trim();
            if payload != "[DONE]" && !payload.is_empty() {
                if let Some(err_msg) = extract_stream_error(payload) {
                    return Err(ProviderError::Http(format!(
                        "Error stream penyedia utama: {err_msg}"
                    )));
                }
                if let Ok(evt) = serde_json::from_str::<ChatStreamChunk>(payload) {
                    if let Some(u) = evt.usage {
                        usage.input_tokens = u.prompt_tokens.or(usage.input_tokens);
                        usage.output_tokens = u.completion_tokens.or(usage.output_tokens);
                    }
                    if let Some(choice) = evt.choices.into_iter().next() {
                        if !choice.delta.tool_calls.is_empty() {
                            apply_stream_tool_deltas(
                                &mut tool_accums,
                                choice.delta.tool_calls,
                                &mut tool_accum_bytes,
                            )?;
                        }
                        if let Some(delta) = choice.delta.content {
                            if !delta.is_empty() {
                                if full_text.len().saturating_add(delta.len())
                                    > MAX_STREAM_BUFFER_BYTES
                                {
                                    return Err(ProviderError::InvalidResponse(
                                        "Respons teks stream penyedia utama melebihi batas maksimum 16 MiB."
                                            .into(),
                                    ));
                                }
                                full_text.push_str(&delta);
                                let _ = delta_tx.send(delta);
                            }
                        }
                    }
                }
            }
        }

        let mut native_tool_calls = Vec::new();
        for (idx, t) in tool_accums
            .into_iter()
            .filter(|t| !t.name.trim().is_empty())
            .enumerate()
        {
            let args = if t.arguments.trim().is_empty() {
                serde_json::json!({})
            } else {
                serde_json::from_str(&t.arguments).map_err(|e| {
                    ProviderError::InvalidResponse(format!(
                        "Argumen JSON tool '{}' tidak valid: {e}",
                        t.name
                    ))
                })?
            };
            native_tool_calls.push(ToolCall {
                id: if t.id.is_empty() {
                    format!("call_{idx}_{}", t.name)
                } else {
                    t.id
                },
                name: t.name,
                arguments: args,
            });
        }

        if full_text.is_empty() && native_tool_calls.is_empty() {
            return Err(ProviderError::InvalidResponse(
                "Stream penyedia utama selesai tanpa teks atau pemanggilan tool.".into(),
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
            thinking_blocks: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{Message, ModelRef};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn debug_redacts_api_key() {
        let adapter = PrimaryProvider::with_config("sk-secret-value-123", "http://localhost", 1000)
            .expect("adapter");
        let debug_str = format!("{adapter:?}");
        assert!(!debug_str.contains("sk-secret-value-123"));
        assert!(debug_str.contains("REDACTED"));
    }

    #[tokio::test]
    async fn sends_neutral_request_and_parses_usage() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(header("authorization", "Bearer test-key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{ "message": { "content": "Selesai dianalisis." } }],
                "usage": { "prompt_tokens": 120, "completion_tokens": 45 }
            })))
            .mount(&server)
            .await;

        let adapter = PrimaryProvider::with_config("test-key", server.uri(), 10_000).unwrap();
        let req = ProviderRequest {
            request_ref: "req-1".into(),
            model: ModelRef::new("openai", "gpt-4o-mini"),
            history: vec![Message::user("Cek bug", vec![])],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };

        let res = adapter.send(&req).await.expect("response");
        assert_eq!(res.text, "Selesai dianalisis.");
        assert_eq!(res.usage.input_tokens, Some(120));
        assert_eq!(res.usage.output_tokens, Some(45));
    }

    #[tokio::test]
    async fn rejects_context_over_limit_without_truncating() {
        let adapter = PrimaryProvider::with_config("test-key", "http://127.0.0.1:9", 10).unwrap();
        let req = ProviderRequest {
            request_ref: "req-big".into(),
            model: ModelRef::new("openai", "gpt-4o-mini"),
            history: vec![Message::user(
                "Pesan ini lebih dari sepuluh karakter",
                vec![],
            )],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };

        let err = adapter.send(&req).await.unwrap_err();
        assert!(matches!(err, ProviderError::ContextLimitExceeded { .. }));
    }

    #[tokio::test]
    async fn transmits_reasoning_effort_when_selected_and_omits_when_none() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{ "message": { "content": "OK" } }]
            })))
            .mount(&server)
            .await;

        let adapter =
            PrimaryProvider::with_named_config("bangunweb", "k", server.uri(), 50_000).unwrap();
        assert_eq!(adapter.provider_name(), "bangunweb");

        let req_with = ProviderRequest {
            request_ref: "r1".into(),
            model: ModelRef::new("bangunweb", "gpt-6.2-sol"),
            history: vec![Message::user("hi", vec![])],
            context_files: vec![],
            reasoning_effort: Some(crate::provider::ReasoningEffort::High),
            system_preamble: None,
            tools: vec![],
        };
        adapter.send(&req_with).await.unwrap();

        let req_none = ProviderRequest {
            request_ref: "r2".into(),
            model: ModelRef::new("bangunweb", "gpt-4o-mini"),
            history: vec![Message::user("hi", vec![])],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };
        adapter.send(&req_none).await.unwrap();

        let received = server.received_requests().await.unwrap();
        let b1: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
        let b2: serde_json::Value = serde_json::from_slice(&received[1].body).unwrap();
        assert_eq!(b1["reasoning_effort"], "high");
        assert!(b2.get("reasoning_effort").is_none());
    }

    #[tokio::test]
    async fn streams_sse_deltas_and_captures_final_usage() {
        let server = MockServer::start().await;
        let sse_body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Halo \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Harness!\"}}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":30,\"completion_tokens\":12}}\n\n",
            "data: [DONE]\n\n"
        );
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_body),
            )
            .mount(&server)
            .await;

        let adapter = PrimaryProvider::with_config("k", server.uri(), 50_000).unwrap();
        let req = ProviderRequest {
            request_ref: "r-stream".into(),
            model: ModelRef::new("openai", "gpt-6.2-sol"),
            history: vec![Message::user("hi", vec![])],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let res = adapter.send_stream(&req, tx).await.unwrap();
        assert_eq!(res.text, "Halo Harness!");
        assert_eq!(res.usage.input_tokens, Some(30));
        assert_eq!(res.usage.output_tokens, Some(12));
        let mut deltas = Vec::new();
        while let Ok(d) = rx.try_recv() {
            deltas.push(d);
        }
        assert_eq!(deltas, vec!["Halo ", "Harness!"]);
    }

    #[tokio::test]
    async fn streams_native_tool_calls_and_sends_tool_result_roundtrip() {
        let server = MockServer::start().await;
        let sse_body = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_abc\",\"type\":\"function\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"main.rs\\\"}\"}}]}}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":40,\"completion_tokens\":15}}\n\n",
            "data: [DONE]\n\n"
        );
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_body),
            )
            .mount(&server)
            .await;

        let adapter = PrimaryProvider::with_config("k", server.uri(), 50_000).unwrap();
        let tools = vec![ToolDefinition {
            name: "read_file".into(),
            description: "Read a file".into(),
            parameters: serde_json::json!({"type": "object"}),
        }];
        let req = ProviderRequest {
            request_ref: "r-tool".into(),
            model: ModelRef::new("openai", "gpt-6.2-sol"),
            history: vec![Message::user("Baca main.rs", vec![])],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: tools.clone(),
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let res = adapter.send_stream(&req, tx).await.unwrap();
        assert_eq!(res.native_tool_calls.len(), 1);
        assert_eq!(res.native_tool_calls[0].id, "call_abc");
        assert_eq!(res.native_tool_calls[0].name, "read_file");
        assert_eq!(res.native_tool_calls[0].arguments["path"], "main.rs");

        // Second turn with assistant tool_calls + tool result
        let req2 = ProviderRequest {
            request_ref: "r-tool-2".into(),
            model: ModelRef::new("openai", "gpt-6.2-sol"),
            history: vec![
                Message::user("Baca main.rs", vec![]),
                Message::assistant_with_tools(
                    "",
                    res.native_tool_calls.clone(),
                    vec![],
                    "openai:gpt-6.2-sol",
                ),
                Message::tool_result("call_abc", "read_file", "fn main() {}"),
            ],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools,
        };
        let (tx2, _rx2) = tokio::sync::mpsc::unbounded_channel();
        let _ = adapter.send_stream(&req2, tx2).await.unwrap();

        let received = server.received_requests().await.unwrap();
        let body2: serde_json::Value = serde_json::from_slice(&received[1].body).unwrap();
        assert_eq!(body2["tool_choice"], "auto");
        assert_eq!(body2["messages"][1]["tool_calls"][0]["id"], "call_abc");
        assert_eq!(body2["messages"][2]["role"], "tool");
        assert_eq!(body2["messages"][2]["tool_call_id"], "call_abc");
    }

    #[test]
    fn retry_policy_matches_sdk_defaults() {
        use reqwest::header::HeaderMap;
        use reqwest::StatusCode;
        let empty = HeaderMap::new();
        // maxRetries=2 → retries on attempt 0 and 1 only.
        for code in [408u16, 409, 429, 500, 502, 503, 504] {
            let status = StatusCode::from_u16(code).unwrap();
            assert!(
                transient_retry_delay(status, &empty, 0).is_some(),
                "code {code} attempt 0"
            );
            assert!(
                transient_retry_delay(status, &empty, 1).is_some(),
                "code {code} attempt 1"
            );
            assert!(
                transient_retry_delay(status, &empty, 2).is_none(),
                "code {code} attempt 2"
            );
        }
        for code in [400u16, 401, 403, 404, 422] {
            let status = StatusCode::from_u16(code).unwrap();
            assert!(
                transient_retry_delay(status, &empty, 0).is_none(),
                "code {code} must not retry"
            );
        }
        let mut headers = HeaderMap::new();
        headers.insert(reqwest::header::RETRY_AFTER, "120".parse().unwrap());
        assert_eq!(
            transient_retry_delay(StatusCode::TOO_MANY_REQUESTS, &headers, 0),
            Some(Duration::from_secs(15))
        );
        assert_eq!(
            transient_retry_delay(StatusCode::TOO_MANY_REQUESTS, &empty, 1),
            Some(Duration::from_secs(2))
        );
    }

    #[tokio::test]
    async fn surfaces_retry_after_on_http_429() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "5"))
            .mount(&server)
            .await;

        let adapter = PrimaryProvider::with_config("key", server.uri(), 50_000).unwrap();
        let req = ProviderRequest {
            request_ref: "r-429".into(),
            model: ModelRef::new("openai", "gpt-4o-mini"),
            history: vec![Message::user("halo", vec![])],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };
        let err = adapter.send(&req).await.unwrap_err().to_string();
        assert!(err.contains("429"));
        assert!(err.contains("5 detik"));
    }

    #[tokio::test]
    async fn invalid_utf8_in_sse_does_not_stall_and_oversized_index_ignored() {
        let server = MockServer::start().await;
        let mut sse = b"data: {\"choices\":[{\"delta\":{\"content\":\"Hi".to_vec();
        sse.push(0xFF);
        sse.extend_from_slice(b"\"}}]}\n\ndata: [DONE]\n\n");

        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_bytes(sse),
            )
            .mount(&server)
            .await;

        let adapter = PrimaryProvider::with_config("key", server.uri(), 50_000).unwrap();
        let req = ProviderRequest {
            request_ref: "r-utf8".into(),
            model: ModelRef::new("openai", "gpt-4o-mini"),
            history: vec![Message::user("halo", vec![])],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let resp = adapter.send_stream(&req, tx).await.unwrap();
        assert!(resp.text.contains("Hi"));

        let mut accum = Vec::new();
        let mut accum_bytes = 0usize;
        apply_stream_tool_deltas(
            &mut accum,
            vec![ChatStreamToolCallDelta {
                index: usize::MAX,
                id: Some("bad".into()),
                function: None,
            }],
            &mut accum_bytes,
        )
        .unwrap();
        assert!(accum.is_empty());

        accum_bytes = MAX_STREAM_BUFFER_BYTES;
        let cap_err = apply_stream_tool_deltas(
            &mut accum,
            vec![ChatStreamToolCallDelta {
                index: 0,
                id: Some("c1".into()),
                function: Some(ChatStreamFunctionDelta {
                    name: Some("read_file".into()),
                    arguments: Some("{}".into()),
                }),
            }],
            &mut accum_bytes,
        )
        .unwrap_err();
        assert!(matches!(cap_err, ProviderError::InvalidResponse(_)));
    }

    #[tokio::test]
    async fn handles_null_tool_calls_and_null_error_in_sse() {
        let server = MockServer::start().await;
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Halo \",\"tool_calls\":null}}],\"error\":null}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"dunia\",\"tool_calls\":null}}],\"error\":null}\n\n",
            "data: [DONE]\n\n"
        );
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse),
            )
            .mount(&server)
            .await;

        let adapter = PrimaryProvider::with_config("key", server.uri(), 50_000).unwrap();
        let req = ProviderRequest {
            request_ref: "r-nulls".into(),
            model: ModelRef::new("openai", "gpt-4o-mini"),
            history: vec![Message::user("halo", vec![])],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let resp = adapter.send_stream(&req, tx).await.unwrap();
        assert_eq!(resp.text, "Halo dunia");
    }

    #[tokio::test]
    async fn send_stream_empty_response_returns_invalid_response() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string("data: [DONE]\n\n"),
            )
            .mount(&server)
            .await;

        let adapter = PrimaryProvider::with_config("key", server.uri(), 50_000).unwrap();
        let req = ProviderRequest {
            request_ref: "r-empty".into(),
            model: ModelRef::new("openai", "gpt-4o-mini"),
            history: vec![Message::user("halo", vec![])],
            context_files: vec![],
            reasoning_effort: None,
            system_preamble: None,
            tools: vec![],
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let err = adapter.send_stream(&req, tx).await.unwrap_err();
        assert!(matches!(err, ProviderError::InvalidResponse(_)));
    }
}
