pub mod catalog;
pub mod primary;
pub mod registry;
pub mod secondary;

use std::fmt;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Canonical reference to a provider and model, formatted as `<provider>:<model>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider: String,
    pub model: String,
}

impl ModelRef {
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ProviderError> {
        let (provider, model) = raw.split_once(':').ok_or_else(|| {
            ProviderError::UnsupportedProvider(format!(
                "Format model harus '<provider>:<model>', diterima: '{raw}'"
            ))
        })?;
        let provider = provider.trim();
        let model = model.trim();
        if provider.is_empty() || model.is_empty() {
            return Err(ProviderError::UnsupportedProvider(format!(
                "Provider atau nama model kosong: '{raw}'"
            )));
        }
        Ok(Self::new(provider, model))
    }

    pub fn as_id(&self) -> String {
        format!("{}:{}", self.provider, self.model)
    }
}

impl fmt::Display for ModelRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.provider, self.model)
    }
}

/// Reasoning effort level supported by reasoning-capable models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl ReasoningEffort {
    pub fn parse(raw: &str) -> Result<Self, ProviderError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "low" => Ok(Self::Low),
            "medium" | "med" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "xhigh" | "extra_high" | "very_high" => Ok(Self::XHigh),
            "max" => Ok(Self::Max),
            other => Err(ProviderError::UnsupportedProvider(format!(
                "Level effort tidak dikenal: '{other}' (gunakan low, medium, high, xhigh, atau max)"
            ))),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }

    /// Wire representation for OpenAI-compatible `/chat/completions` `reasoning_effort`.
    pub fn as_wire_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh | Self::Max => "xhigh",
        }
    }
}

impl fmt::Display for ReasoningEffort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Provider-neutral message role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ProviderError> {
        match raw {
            "system" => Ok(Role::System),
            "user" => Ok(Role::User),
            "assistant" => Ok(Role::Assistant),
            "tool" => Ok(Role::Tool),
            other => Err(ProviderError::InvalidResponse(format!(
                "Peran pesan tidak dikenal: {other}"
            ))),
        }
    }
}

/// Provider-neutral function tool schema passed to capable models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

/// Provider-neutral native tool invocation returned by a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub arguments: serde_json::Value,
}

/// Snapshot of a user-selected project file read under the access policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextFileSnapshot {
    pub relative_path: String,
    pub content: String,
    pub sha256: String,
}

/// Provider-neutral file change proposal returned by a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileProposal {
    pub relative_path: String,
    pub proposed_content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
}

/// Persisted record of a user's diff review decision for a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffDecisionRecord {
    pub relative_path: String,
    pub accepted: bool,
    pub applied: bool,
    pub snapshot_sha256: String,
}

/// Provider-neutral message stored in session history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proposals: Vec<FileProposal>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<DiffDecisionRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thinking_blocks: Vec<serde_json::Value>,
}

impl Message {
    pub fn user(text: impl Into<String>, context_paths: Vec<String>) -> Self {
        Self {
            role: Role::User,
            text: text.into(),
            context_paths,
            proposals: Vec::new(),
            decisions: Vec::new(),
            model_ref: None,
            tool_calls: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            thinking_blocks: Vec::new(),
        }
    }

    pub fn assistant(
        text: impl Into<String>,
        proposals: Vec<FileProposal>,
        model_ref: impl Into<String>,
    ) -> Self {
        Self {
            role: Role::Assistant,
            text: text.into(),
            context_paths: Vec::new(),
            proposals,
            decisions: Vec::new(),
            model_ref: Some(model_ref.into()),
            tool_calls: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            thinking_blocks: Vec::new(),
        }
    }

    pub fn assistant_with_tools(
        text: impl Into<String>,
        tool_calls: Vec<ToolCall>,
        proposals: Vec<FileProposal>,
        model_ref: impl Into<String>,
    ) -> Self {
        Self {
            role: Role::Assistant,
            text: text.into(),
            context_paths: Vec::new(),
            proposals,
            decisions: Vec::new(),
            model_ref: Some(model_ref.into()),
            tool_calls,
            tool_call_id: None,
            tool_name: None,
            thinking_blocks: Vec::new(),
        }
    }

    pub fn tool_result(
        tool_call_id: impl Into<String>,
        tool_name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: Role::Tool,
            text: content.into(),
            context_paths: Vec::new(),
            proposals: Vec::new(),
            decisions: Vec::new(),
            model_ref: None,
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
            tool_name: Some(tool_name.into()),
            thinking_blocks: Vec::new(),
        }
    }
}

/// Session-owned, provider-neutral conversation history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationHistory {
    messages: Vec<Message>,
}

impl ConversationHistory {
    pub fn new() -> Self {
        Self {
            messages: Vec::new(),
        }
    }

    pub fn from_messages(messages: Vec<Message>) -> Self {
        Self { messages }
    }

    pub fn push(&mut self, msg: Message) {
        self.messages.push(msg);
    }

    pub fn push_user(&mut self, text: impl Into<String>, context_paths: Vec<String>) {
        self.messages.push(Message::user(text, context_paths));
    }

    pub fn push_assistant(
        &mut self,
        text: impl Into<String>,
        proposals: Vec<FileProposal>,
        model_ref: impl Into<String>,
    ) {
        self.messages
            .push(Message::assistant(text, proposals, model_ref));
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    pub fn messages_mut(&mut self) -> &mut Vec<Message> {
        &mut self.messages
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Character footprint (Unicode scalar values, not UTF-8 bytes) used for context guards.
    pub fn estimated_chars(&self) -> usize {
        self.messages
            .iter()
            .map(|m| {
                m.text.chars().count()
                    + m.proposals
                        .iter()
                        .map(|p| {
                            p.relative_path.chars().count() + p.proposed_content.chars().count()
                        })
                        .sum::<usize>()
                    + m.tool_calls
                        .iter()
                        .map(|tc| {
                            tc.name.chars().count() + tc.arguments.to_string().chars().count()
                        })
                        .sum::<usize>()
            })
            .sum()
    }

    /// Returns true if any message references context files or proposals (meaning file excerpts may exist in history).
    pub fn may_contain_file_excerpts(&self) -> bool {
        self.messages.iter().any(|m| {
            !m.context_paths.is_empty() || !m.proposals.is_empty() || m.text.contains("```")
        })
    }
}

/// Normalized token usage reported by a provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

/// Provider-neutral request payload constructed by the session manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRequest {
    pub request_ref: String,
    pub model: ModelRef,
    pub history: Vec<Message>,
    pub context_files: Vec<ContextFileSnapshot>,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub system_preamble: Option<String>,
    pub tools: Vec<ToolDefinition>,
}

impl ProviderRequest {
    /// Total character footprint of system preamble, history, plus selected context files.
    pub fn estimated_chars(&self) -> usize {
        let preamble_chars = self
            .system_preamble
            .as_ref()
            .map_or(0, |s| s.chars().count());
        let history_chars: usize = self
            .history
            .iter()
            .map(|m| {
                m.text.chars().count()
                    + m.proposals
                        .iter()
                        .map(|p| {
                            p.relative_path.chars().count() + p.proposed_content.chars().count()
                        })
                        .sum::<usize>()
                    + m.tool_calls
                        .iter()
                        .map(|tc| {
                            tc.name.chars().count() + tc.arguments.to_string().chars().count()
                        })
                        .sum::<usize>()
            })
            .sum();
        let file_chars: usize = self
            .context_files
            .iter()
            .map(|f| f.relative_path.chars().count() + f.content.chars().count())
            .sum();
        let tool_chars: usize = self
            .tools
            .iter()
            .map(|t| {
                t.name.chars().count()
                    + t.description.chars().count()
                    + t.parameters.to_string().chars().count()
            })
            .sum();
        preamble_chars + history_chars + file_chars + tool_chars
    }

    /// Renders active extensions preamble and selected context files into a deterministic system block.
    pub fn render_context_block(&self) -> Option<String> {
        let mut sections = Vec::new();
        if let Some(pre) = self
            .system_preamble
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sections.push(pre.to_string());
        }
        if !self.context_files.is_empty() {
            let mut out = String::from("Konteks file proyek yang diizinkan:\n");
            for file in &self.context_files {
                out.push_str(&format!(
                    "\n--- FILE: {} ---\n{}\n--- END FILE: {} ---\n",
                    file.relative_path, file.content, file.relative_path
                ));
            }
            sections.push(out);
        }
        if sections.is_empty() {
            None
        } else {
            Some(sections.join("\n\n"))
        }
    }
}

/// Structured MCP tool invocation requested by the model (always requires explicit user approval).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolCallRequest {
    pub server_id: String,
    pub tool_name: String,
    #[serde(default)]
    pub arguments: serde_json::Value,
}

/// Provider-neutral response returned by a provider adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderResponse {
    pub request_ref: String,
    pub model_ref: String,
    pub text: String,
    pub proposals: Vec<FileProposal>,
    pub tool_calls: Vec<McpToolCallRequest>,
    pub native_tool_calls: Vec<ToolCall>,
    pub usage: TokenUsage,
    pub thinking_blocks: Vec<serde_json::Value>,
}

/// Validates provider base URLs: HTTPS is required, except plain HTTP to loopback hosts
/// (localhost / 127.0.0.1 / ::1) which is allowed for local proxies and mock servers.
pub fn is_allowed_provider_base_url(raw: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.host_str().is_none() {
        return false;
    }
    match parsed.scheme() {
        "https" => true,
        "http" => matches!(
            parsed.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
        ),
        _ => false,
    }
}

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("Kredensial untuk {provider} belum diatur ({env_var}). {guidance}")]
    MissingCredentials {
        provider: String,
        env_var: String,
        guidance: String,
    },

    #[error("Konteks melebihi kapasitas model ({estimated_chars} karakter > batas {max_chars}). Persempit konteks terlebih dahulu.")]
    ContextLimitExceeded {
        estimated_chars: usize,
        max_chars: usize,
    },

    #[error("Kesalahan HTTP/jaringan penyedia: {0}")]
    Http(String),

    #[error("Respons penyedia tidak valid: {0}")]
    InvalidResponse(String),

    #[error("Permintaan dibatalkan oleh pengguna.")]
    Cancelled,

    #[error("Permintaan melebihi batas waktu (timeout).")]
    Timeout,

    #[error("Penyedia atau format model tidak didukung: {0}")]
    UnsupportedProvider(String),
}

/// Neutral contract implemented by every AI provider adapter.
#[async_trait]
pub trait ProviderAdapter: Send + Sync {
    fn provider_name(&self) -> &str;

    fn max_context_chars(&self) -> usize {
        120_000
    }

    async fn send(&self, request: &ProviderRequest) -> Result<ProviderResponse, ProviderError>;

    /// Streams incremental text deltas over `delta_tx` and returns the complete response.
    /// Default implementation falls back to `send`.
    async fn send_stream(
        &self,
        request: &ProviderRequest,
        delta_tx: tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<ProviderResponse, ProviderError> {
        let resp = self.send(request).await?;
        if !resp.text.is_empty() {
            let _ = delta_tx.send(resp.text.clone());
        }
        Ok(resp)
    }
}

/// Decodes valid UTF-8 prefixes from `raw_buf` into `line_buf`, replacing invalid byte sequences
/// with U+FFFD so streaming never stalls or grows `raw_buf` unboundedly.
pub fn append_utf8_stream_chunk(raw_buf: &mut Vec<u8>, line_buf: &mut String) {
    loop {
        match std::str::from_utf8(raw_buf) {
            Ok(s) => {
                line_buf.push_str(s);
                raw_buf.clear();
                break;
            }
            Err(e) => {
                let valid = e.valid_up_to();
                if valid > 0 {
                    if let Ok(s) = std::str::from_utf8(&raw_buf[..valid]) {
                        line_buf.push_str(s);
                    }
                    raw_buf.drain(..valid);
                    continue;
                }
                if let Some(err_len) = e.error_len() {
                    line_buf.push('\u{FFFD}');
                    raw_buf.drain(..err_len);
                } else {
                    // Incomplete multi-byte UTF-8 sequence at end of chunk; wait for next chunk.
                    break;
                }
            }
        }
    }
}

/// Reads and truncates a non-2xx HTTP error response body for diagnostics.
pub async fn read_http_error_snippet(resp: reqwest::Response) -> String {
    let Ok(text) = resp.text().await else {
        return String::new();
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let clipped: String = trimmed.chars().take(400).collect();
    format!(": {clipped}")
}

fn find_closing_fence(after_marker: &str) -> Option<(usize, usize)> {
    let mut offset = 0usize;
    for line in after_marker.split_inclusive('\n') {
        let line_no_nl = line.trim_end_matches(['\r', '\n']);
        if line_no_nl.trim() == "```" {
            return Some((offset, offset + line.len()));
        }
        offset += line.len();
    }
    after_marker.find("```").map(|idx| (idx, idx + 3))
}

/// Extracts optional structured `harness-mcp` (legacy `dalang-mcp`) JSON blocks requesting an MCP `tools/call`.
pub fn extract_mcp_tool_calls(text: &str) -> Vec<McpToolCallRequest> {
    let mut calls = Vec::new();
    let markers = ["```harness-mcp", "```dalang-mcp"];
    let mut rest = text;
    loop {
        let next = markers
            .iter()
            .filter_map(|marker| rest.find(marker).map(|idx| (idx, *marker)))
            .min_by_key(|(idx, _)| *idx);
        let Some((start, marker)) = next else {
            break;
        };
        let after_marker = &rest[start + marker.len()..];
        let Some((end, next_offset)) = find_closing_fence(after_marker) else {
            break;
        };
        let block = after_marker[..end].trim();
        if let Ok(single) = serde_json::from_str::<McpToolCallRequest>(block) {
            calls.push(single);
        } else if let Ok(many) = serde_json::from_str::<Vec<McpToolCallRequest>>(block) {
            calls.extend(many);
        }
        rest = &after_marker[next_offset..];
    }
    calls
}

/// Extracts optional structured `harness-proposal` (legacy `dalang-proposal`) JSON blocks from assistant text.
pub fn extract_proposals(text: &str) -> Vec<FileProposal> {
    let mut proposals = Vec::new();
    let markers = ["```harness-proposal", "```dalang-proposal"];
    let mut rest = text;
    loop {
        let next = markers
            .iter()
            .filter_map(|marker| rest.find(marker).map(|idx| (idx, *marker)))
            .min_by_key(|(idx, _)| *idx);
        let Some((start, marker)) = next else {
            break;
        };
        let after_marker = &rest[start + marker.len()..];
        let Some((end, next_offset)) = find_closing_fence(after_marker) else {
            break;
        };
        let block = after_marker[..end].trim();
        if let Ok(single) = serde_json::from_str::<FileProposal>(block) {
            proposals.push(single);
        } else if let Ok(many) = serde_json::from_str::<Vec<FileProposal>>(block) {
            proposals.extend(many);
        }
        rest = &after_marker[next_offset..];
    }
    proposals
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_model_ref_and_rejects_malformed() {
        let m = ModelRef::parse("openai:gpt-4o-mini").unwrap();
        assert_eq!(m.provider, "openai");
        assert_eq!(m.model, "gpt-4o-mini");
        assert_eq!(m.as_id(), "openai:gpt-4o-mini");

        assert!(ModelRef::parse("gpt-4o-mini").is_err());
        assert!(ModelRef::parse("openai:").is_err());
    }

    #[test]
    fn extracts_structured_file_proposals() {
        let text = r#"Berikut usulan perubahan:
```dalang-proposal
{"relative_path":"src/app.rs","proposed_content":"fn main() {}\n","rationale":"fix"}
```"#;
        let proposals = extract_proposals(text);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].relative_path, "src/app.rs");
    }

    #[test]
    fn provider_base_url_requires_https_except_loopback() {
        assert!(is_allowed_provider_base_url("https://api.openai.com/v1"));
        assert!(is_allowed_provider_base_url("http://127.0.0.1:8080/v1"));
        assert!(is_allowed_provider_base_url("http://localhost:11434/v1"));
        assert!(is_allowed_provider_base_url("http://[::1]:8080/v1"));
        assert!(!is_allowed_provider_base_url("http://api.openai.com/v1"));
        assert!(!is_allowed_provider_base_url("http://192.168.1.10:8080/v1"));
        assert!(!is_allowed_provider_base_url("file:///etc/passwd"));
        assert!(!is_allowed_provider_base_url("not a url"));
    }
}
