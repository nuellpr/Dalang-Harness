use std::time::{Duration, SystemTime, UNIX_EPOCH};

use thiserror::Error;
use tokio::sync::watch;

use crate::context::policy::{ContextPolicy, PolicyError};
use crate::provider::{
    ContextFileSnapshot, ConversationHistory, Message, ModelRef, ProviderAdapter, ProviderError,
    ProviderRequest, ProviderResponse, ReasoningEffort, Role, ToolDefinition,
};
use crate::ui::context::{build_payload_preview, PayloadPreview};

pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
pub const HIGH_EFFORT_REQUEST_TIMEOUT: Duration = Duration::from_secs(600);

/// OpenCode v2.6.7 session-compaction defaults: auto=true, keep=15000 tokens, background=true.
pub const COMPACTION_KEEP_TOKENS: usize = 15_000;
/// OpenCode reserve floor: max(15% of context limit, 16000 tokens when limit >= 32000).
pub const COMPACTION_RESERVE_MIN_TOKENS: usize = 16_000;
pub const COMPACTION_RESERVE_PCT: usize = 15;

/// OpenCode auto-compaction trigger threshold (in characters, 4 chars ≈ 1 token):
/// `limit - max(floor(limit * 15%), 16000 if limit >= 32000 else 0)` tokens.
pub fn auto_compact_threshold_chars(max_context_chars: usize) -> usize {
    let limit_tokens = max_context_chars / 4;
    let pct_reserve = limit_tokens * COMPACTION_RESERVE_PCT / 100;
    let min_reserve = if limit_tokens >= 32_000 {
        COMPACTION_RESERVE_MIN_TOKENS
    } else {
        0
    };
    let reserve = pct_reserve.max(min_reserve).min(limit_tokens);
    limit_tokens.saturating_sub(reserve) * 4
}

fn message_footprint_chars(msg: &Message) -> usize {
    msg.text.chars().count()
        + msg
            .proposals
            .iter()
            .map(|p| p.relative_path.chars().count() + p.proposed_content.chars().count())
            .sum::<usize>()
        + msg
            .tool_calls
            .iter()
            .map(|tc| tc.name.chars().count() + tc.arguments.to_string().chars().count())
            .sum::<usize>()
}

fn build_compaction_summary(older: &[Message], reason: &str) -> Message {
    const MAX_SUMMARY_BULLETS: usize = 30;
    const MAX_SUMMARY_CHARS: usize = 4_000;
    let mut bullets = Vec::with_capacity(older.len());
    for msg in older {
        if msg.role == Role::System && msg.text.starts_with("Ringkasan ") {
            for line in msg.text.lines().skip(1) {
                let trimmed = line.trim();
                if !trimmed.is_empty()
                    && !trimmed.starts_with("Ringkasan ")
                    && !trimmed.starts_with("- (...")
                {
                    bullets.push(trimmed.to_string());
                }
            }
            continue;
        }
        let preview: String = msg
            .text
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(120)
            .collect();
        bullets.push(format!("- [{}] {}", msg.role.as_str(), preview));
    }
    let mut summary_lines = Vec::new();
    summary_lines.push(format!(
        "Ringkasan {} pesan sebelumnya ({reason}):",
        older.len()
    ));
    if bullets.len() > MAX_SUMMARY_BULLETS {
        let dropped = bullets.len() - MAX_SUMMARY_BULLETS;
        summary_lines.push(format!("- (... {dropped} entri lama diringkas ...)"));
        bullets = bullets.split_off(dropped);
    }
    summary_lines.extend(bullets);
    let mut summary_text = summary_lines.join("\n");
    if summary_text.chars().count() > MAX_SUMMARY_CHARS {
        summary_text = summary_text.chars().take(MAX_SUMMARY_CHARS).collect();
        summary_text.push_str("\n- (... ringkasan dipotong ...)");
    }
    Message {
        role: Role::System,
        text: summary_text,
        context_paths: Vec::new(),
        proposals: Vec::new(),
        decisions: Vec::new(),
        model_ref: None,
        tool_calls: Vec::new(),
        tool_call_id: None,
        tool_name: None,
        thinking_blocks: Vec::new(),
    }
}

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("Tugas tidak boleh kosong.")]
    EmptyTask,

    #[error(transparent)]
    Policy(#[from] PolicyError),

    #[error(transparent)]
    Provider(#[from] ProviderError),
}

/// Handle held by the UI/caller to cancel an in-flight provider request.
#[derive(Debug, Clone)]
pub struct CancelHandle {
    tx: watch::Sender<bool>,
}

impl CancelHandle {
    pub fn cancel(&self) {
        let _ = self.tx.send(true);
    }
}

/// Receiver awaited alongside the provider request.
#[derive(Debug, Clone)]
pub struct CancelSignal {
    rx: watch::Receiver<bool>,
}

impl CancelSignal {
    pub fn is_cancelled(&self) -> bool {
        *self.rx.borrow()
    }

    pub async fn cancelled(&mut self) {
        if *self.rx.borrow() {
            return;
        }
        while self.rx.changed().await.is_ok() {
            if *self.rx.borrow() {
                return;
            }
        }
        // Sender dropped without cancelling: pend forever so it does not spuriously cancel.
        std::future::pending::<()>().await;
    }
}

pub fn cancel_pair() -> (CancelHandle, CancelSignal) {
    let (tx, rx) = watch::channel(false);
    (CancelHandle { tx }, CancelSignal { rx })
}

/// Core project-scoped session state and cancellable async runner.
#[derive(Debug, Clone)]
pub struct SessionRunner {
    pub active_model: ModelRef,
    pub active_effort: Option<ReasoningEffort>,
    pub system_preamble: Option<String>,
    pub history: ConversationHistory,
    pub policy: ContextPolicy,
    pub last_snapshots: Vec<ContextFileSnapshot>,
    pub timeout: Duration,
    request_seq: u64,
}

impl SessionRunner {
    pub fn new(active_model: ModelRef, policy: ContextPolicy) -> Self {
        Self {
            active_model,
            active_effort: None,
            system_preamble: None,
            history: ConversationHistory::new(),
            policy,
            last_snapshots: Vec::new(),
            timeout: DEFAULT_REQUEST_TIMEOUT,
            request_seq: 0,
        }
    }

    /// Explicitly compacts older messages into one summary message while preserving the most recent
    /// `keep_last_messages`. Also used by `/compact`.
    pub fn compact_history(&mut self, keep_last_messages: usize) -> usize {
        let len = self.history.len();
        if len <= keep_last_messages || len == 0 {
            return 0;
        }
        let messages = self.history.messages();
        let mut split_at = len - keep_last_messages.max(1);
        // Never split inside an assistant(tool_calls)->tool_result group or start recent on Tool/Assistant.
        while split_at > 0 && messages[split_at].role != Role::User {
            split_at -= 1;
        }
        if split_at == 0 {
            return 0;
        }
        let older = &messages[..split_at];
        let recent = messages[split_at..].to_vec();
        let summary_msg = build_compaction_summary(older, "dipadatkan eksplisit oleh pengguna");
        let mut next = Vec::with_capacity(recent.len() + 1);
        next.push(summary_msg);
        next.extend(recent);
        self.history = ConversationHistory::from_messages(next);
        split_at
    }

    /// OpenCode-style token-budget compaction: keeps the recent tail whose estimated footprint is
    /// ≤ `keep_tokens` (4 chars ≈ 1 token) and summarizes the older turns into one system message.
    /// Never splits an assistant(tool_calls)->tool_result group and never starts recent on Tool/Assistant.
    pub fn compact_history_to_token_budget(&mut self, keep_tokens: usize) -> usize {
        let len = self.history.len();
        if len == 0 {
            return 0;
        }
        let messages = self.history.messages();
        let budget_chars = keep_tokens.saturating_mul(4);
        let mut used = 0usize;
        let mut split_at = 0usize;
        for idx in (0..len).rev() {
            let chars = message_footprint_chars(&messages[idx]);
            if used + chars > budget_chars && idx < len - 1 {
                split_at = idx + 1;
                break;
            }
            used = used.saturating_add(chars);
            split_at = idx;
        }
        if split_at == 0 {
            return 0;
        }
        while split_at > 0 && messages[split_at].role != Role::User {
            split_at -= 1;
        }
        if split_at == 0 {
            return 0;
        }
        let older = &messages[..split_at];
        let recent = messages[split_at..].to_vec();
        let summary_msg = build_compaction_summary(
            older,
            "dipadatkan otomatis karena batas konteks; keep 15000 token (OpenCode)",
        );
        let mut next = Vec::with_capacity(recent.len() + 1);
        next.push(summary_msg);
        next.extend(recent);
        self.history = ConversationHistory::from_messages(next);
        split_at
    }

    /// Triggers automatic compaction when the request estimate exceeds OpenCode's threshold
    /// (`limit - max(15%, 16000 if limit >= 32000)`). Returns true when history was compacted.
    pub fn maybe_auto_compact(&mut self, estimated_chars: usize, max_context_chars: usize) -> bool {
        let threshold = auto_compact_threshold_chars(max_context_chars);
        if estimated_chars <= threshold {
            return false;
        }
        self.compact_history_to_token_budget(COMPACTION_KEEP_TOKENS) > 0
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Lightweight copy used by the TUI to run one request off the UI thread. `last_snapshots`
    /// is intentionally not cloned: `submit_agent_step_streaming` re-captures it from the policy
    /// before building the request.
    pub fn fork_for_request(&self) -> Self {
        Self {
            active_model: self.active_model.clone(),
            active_effort: self.active_effort,
            system_preamble: self.system_preamble.clone(),
            history: self.history.clone(),
            policy: self.policy.clone(),
            last_snapshots: Vec::new(),
            timeout: self.timeout,
            request_seq: self.request_seq,
        }
    }

    pub fn effective_timeout(&self) -> Duration {
        if self.timeout == DEFAULT_REQUEST_TIMEOUT
            && matches!(
                self.active_effort,
                Some(ReasoningEffort::High | ReasoningEffort::XHigh | ReasoningEffort::Max)
            )
        {
            HIGH_EFFORT_REQUEST_TIMEOUT
        } else {
            self.timeout
        }
    }

    pub fn next_request_ref(&mut self) -> String {
        self.request_seq += 1;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        format!("req-{pid}-{nanos}-{}", self.request_seq)
    }

    pub fn preview(&self) -> Result<PayloadPreview, PolicyError> {
        build_payload_preview(&self.policy, &self.active_model)
    }

    /// Standard system instruction teaching the model Harness's structured diff proposal format.
    pub fn default_proposal_guidance() -> &'static str {
        "Jika pengguna meminta mengubah atau membuat file proyek, sertakan usulan perubahan menggunakan blok markdown:\n\
         ```harness-proposal\n\
         {\"relative_path\":\"path/relatif/file\",\"proposed_content\":\"isi lengkap file baru\",\"rationale\":\"alasan singkat\"}\n\
         ```\n\
         Jangan mengubah file di luar yang diminta; setiap usulan akan ditinjau sebagai diff oleh pengguna sebelum ditulis."
    }

    /// Sends a user task with currently granted context files to `adapter`.
    /// Cancelling, timing out, or failing auth does NOT mutate files or corrupt history.
    pub async fn submit_task(
        &mut self,
        adapter: &dyn ProviderAdapter,
        task: &str,
        cancel: &mut CancelSignal,
    ) -> Result<ProviderResponse, SessionError> {
        self.submit_task_inner(adapter, task, cancel, None).await
    }

    /// Streams incremental text deltas over `delta_tx` while preserving exact policy, timeout,
    /// and cancellation guarantees.
    pub async fn submit_task_streaming(
        &mut self,
        adapter: &dyn ProviderAdapter,
        task: &str,
        cancel: &mut CancelSignal,
        delta_tx: tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<ProviderResponse, SessionError> {
        self.submit_task_inner(adapter, task, cancel, Some(delta_tx))
            .await
    }

    async fn submit_task_inner(
        &mut self,
        adapter: &dyn ProviderAdapter,
        task: &str,
        cancel: &mut CancelSignal,
        delta_tx: Option<tokio::sync::mpsc::UnboundedSender<String>>,
    ) -> Result<ProviderResponse, SessionError> {
        let trimmed = task.trim();
        if trimmed.is_empty() {
            return Err(SessionError::EmptyTask);
        }

        let snapshots = self.policy.read_all_granted()?;
        let context_paths: Vec<String> =
            snapshots.iter().map(|s| s.relative_path.clone()).collect();

        let user_msg = Message::user(trimmed.to_string(), context_paths);
        let mut outgoing_history = self.history.messages().to_vec();
        outgoing_history.push(user_msg.clone());

        let mut request = ProviderRequest {
            request_ref: self.next_request_ref(),
            model: self.active_model.clone(),
            history: outgoing_history,
            context_files: snapshots.clone(),
            reasoning_effort: self.active_effort,
            system_preamble: self.system_preamble.clone(),
            tools: Vec::new(),
        };

        let mut estimated = request.estimated_chars();
        let max_chars = adapter.max_context_chars();
        if self.maybe_auto_compact(estimated, max_chars) {
            let mut outgoing_history = self.history.messages().to_vec();
            outgoing_history.push(user_msg.clone());
            request.history = outgoing_history;
            estimated = request.estimated_chars();
        }
        if estimated > max_chars {
            return Err(SessionError::Provider(
                ProviderError::ContextLimitExceeded {
                    estimated_chars: estimated,
                    max_chars,
                },
            ));
        }

        if cancel.is_cancelled() {
            return Err(SessionError::Provider(ProviderError::Cancelled));
        }

        let timeout = self.effective_timeout();
        let response = match delta_tx {
            Some(tx) => {
                send_stream_with_idle_timeout(adapter, &request, cancel, tx, timeout).await?
            }
            None => {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => {
                        return Err(SessionError::Provider(ProviderError::Cancelled));
                    }
                    _ = tokio::time::sleep(timeout) => {
                        return Err(SessionError::Provider(ProviderError::Timeout));
                    }
                    res = adapter.send(&request) => res?,
                }
            }
        };

        self.history.push(user_msg);
        self.history.push(crate::provider::Message {
            role: crate::provider::Role::Assistant,
            text: response.text.clone(),
            context_paths: Vec::new(),
            proposals: response.proposals.clone(),
            decisions: Vec::new(),
            model_ref: Some(response.model_ref.clone()),
            tool_calls: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            thinking_blocks: response.thinking_blocks.clone(),
        });
        self.last_snapshots = snapshots;

        Ok(response)
    }

    /// Sends the current `self.history` + native `tools` over streaming SSE without mutating `self.history`
    /// so the caller's agent loop can append `assistant_with_tools` and `tool_result` turns explicitly.
    pub async fn submit_agent_step_streaming(
        &mut self,
        adapter: &dyn ProviderAdapter,
        tools: Vec<ToolDefinition>,
        cancel: &mut CancelSignal,
        delta_tx: tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<ProviderResponse, SessionError> {
        let snapshots = self.policy.read_all_granted()?;
        let mut request = ProviderRequest {
            request_ref: self.next_request_ref(),
            model: self.active_model.clone(),
            history: self.history.messages().to_vec(),
            context_files: snapshots.clone(),
            reasoning_effort: self.active_effort,
            system_preamble: self.system_preamble.clone(),
            tools,
        };

        let mut estimated = request.estimated_chars();
        let max_chars = adapter.max_context_chars();
        if self.maybe_auto_compact(estimated, max_chars) {
            request.history = self.history.messages().to_vec();
            estimated = request.estimated_chars();
        }
        if estimated > max_chars {
            return Err(SessionError::Provider(
                ProviderError::ContextLimitExceeded {
                    estimated_chars: estimated,
                    max_chars,
                },
            ));
        }

        if cancel.is_cancelled() {
            return Err(SessionError::Provider(ProviderError::Cancelled));
        }

        let timeout = self.effective_timeout();
        let response =
            send_stream_with_idle_timeout(adapter, &request, cancel, delta_tx, timeout).await?;

        self.last_snapshots = snapshots;
        Ok(response)
    }
}

async fn send_stream_with_idle_timeout(
    adapter: &dyn ProviderAdapter,
    request: &ProviderRequest,
    cancel: &mut CancelSignal,
    delta_tx: tokio::sync::mpsc::UnboundedSender<String>,
    idle_timeout: Duration,
) -> Result<ProviderResponse, SessionError> {
    let (inner_tx, mut inner_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let mut send_fut = adapter.send_stream(request, inner_tx);
    let sleep = tokio::time::sleep(idle_timeout);
    tokio::pin!(sleep);
    let mut rx_open = true;

    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                return Err(SessionError::Provider(ProviderError::Cancelled));
            }
            maybe_delta = inner_rx.recv(), if rx_open => {
                match maybe_delta {
                    Some(delta) => {
                        if !delta.is_empty() {
                            let _ = delta_tx.send(delta);
                        }
                        sleep.as_mut().reset(tokio::time::Instant::now() + idle_timeout);
                    }
                    None => {
                        rx_open = false;
                    }
                }
            }
            res = &mut send_fut => {
                while let Ok(delta) = inner_rx.try_recv() {
                    if !delta.is_empty() {
                        let _ = delta_tx.send(delta);
                    }
                }
                return res.map_err(SessionError::Provider);
            }
            _ = &mut sleep => {
                return Err(SessionError::Provider(ProviderError::Timeout));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::primary::PrimaryProvider;
    use std::fs;
    use std::path::Path;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn cancellable_request_leaves_history_and_files_untouched() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_secs(5))
                    .set_body_json(serde_json::json!({
                        "choices": [{ "message": { "content": "terlambat" } }]
                    })),
            )
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.txt");
        fs::write(&file, "asli").unwrap();

        let mut policy = ContextPolicy::new(dir.path()).unwrap();
        policy.grant_file(Path::new("note.txt")).unwrap();

        let adapter = PrimaryProvider::with_config("k", server.uri(), 50_000).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);

        let (handle, mut signal) = cancel_pair();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            handle.cancel();
        });

        let err = runner
            .submit_task(&adapter, "Ubah file ini", &mut signal)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            SessionError::Provider(ProviderError::Cancelled)
        ));
        assert!(runner.history.is_empty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "asli");
    }

    #[test]
    fn auto_compact_threshold_matches_opencode_formula() {
        // OpenCode: limit - max(floor(limit * 15%), 16000 if limit >= 32000 else 0)
        let threshold_tokens =
            |limit_tokens: usize| auto_compact_threshold_chars(limit_tokens * 4) / 4;
        assert_eq!(threshold_tokens(128_000), 108_800);
        assert_eq!(threshold_tokens(200_000), 170_000);
        assert_eq!(threshold_tokens(32_000), 16_000);
        assert_eq!(threshold_tokens(16_000), 13_600);
        assert_eq!(COMPACTION_KEEP_TOKENS, 15_000);
        assert_eq!(COMPACTION_RESERVE_MIN_TOKENS, 16_000);
    }

    #[test]
    fn token_budget_compaction_keeps_recent_tail_and_summarizes_older() {
        let dir = tempfile::tempdir().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        for i in 0..6 {
            runner
                .history
                .push_user(format!("pertanyaan {i} {}", "x".repeat(80)), vec![]);
            runner.history.push_assistant(
                format!("jawaban {i} {}", "y".repeat(80)),
                vec![],
                "openai:gpt-4o-mini",
            );
        }
        let before = runner.history.len();
        // Budget ~50 tokens (200 chars): only the most recent exchange should stay verbatim.
        let compacted = runner.compact_history_to_token_budget(50);
        assert!(compacted > 0);
        assert!(runner.history.len() < before);
        let msgs = runner.history.messages();
        assert_eq!(msgs[0].role, Role::System);
        assert!(msgs[0].text.contains("Ringkasan"));
        assert!(msgs[0].text.contains("keep 15000 token"));
        assert!(msgs.last().unwrap().text.contains("jawaban 5"));
        assert!(msgs[0].text.chars().count() <= 4_100);
    }

    #[test]
    fn maybe_auto_compact_triggers_above_opencode_threshold() {
        let dir = tempfile::tempdir().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        // 128k token context → threshold 108800 tokens (~435200 chars); keep budget 15000 tokens.
        let max_chars = 128_000 * 4;
        for i in 0..520 {
            runner
                .history
                .push_user(format!("pesan {i} {}", "a".repeat(950)), vec![]);
        }
        let before = runner.history.len();
        let estimated: usize = runner.history.estimated_chars();
        assert!(estimated > auto_compact_threshold_chars(max_chars));
        assert!(runner.maybe_auto_compact(estimated, max_chars));
        assert!(runner.history.len() < before);
        assert!(runner.history.estimated_chars() < estimated);
        // Below threshold: no compaction.
        let mut runner2 = SessionRunner::new(
            ModelRef::new("openai", "gpt-4o-mini"),
            ContextPolicy::new(dir.path()).unwrap(),
        );
        runner2.history.push_user("halo".to_string(), vec![]);
        assert!(!runner2.maybe_auto_compact(10, max_chars));
    }

    #[test]
    fn explicit_compact_history_summarizes_older_turns_and_keeps_recent() {
        let dir = tempfile::tempdir().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        for i in 1..=6 {
            runner.history.push_user(format!("Tugas {i}"), vec![]);
        }
        let compacted = runner.compact_history(2);
        assert_eq!(compacted, 4);
        assert_eq!(runner.history.len(), 3);
        assert_eq!(runner.history.messages()[0].role, Role::System);
        assert!(runner.history.messages()[0].text.contains("Tugas 1"));
        assert_eq!(runner.history.messages()[1].text, "Tugas 5");
        assert_eq!(runner.history.messages()[2].text, "Tugas 6");
    }

    #[test]
    fn effective_timeout_scales_for_high_effort_and_respects_override() {
        let dir = tempfile::tempdir().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        assert_eq!(runner.effective_timeout(), Duration::from_secs(300));

        runner.active_effort = Some(ReasoningEffort::High);
        assert_eq!(runner.effective_timeout(), Duration::from_secs(600));

        runner.active_effort = Some(ReasoningEffort::XHigh);
        assert_eq!(runner.effective_timeout(), Duration::from_secs(600));

        runner.active_effort = Some(ReasoningEffort::Max);
        assert_eq!(runner.effective_timeout(), Duration::from_secs(600));

        runner.active_effort = Some(ReasoningEffort::Medium);
        assert_eq!(runner.effective_timeout(), Duration::from_secs(300));

        let custom = runner.with_timeout(Duration::from_secs(42));
        assert_eq!(custom.effective_timeout(), Duration::from_secs(42));
    }

    #[tokio::test]
    async fn streaming_times_out_when_idle_beyond_timeout() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(400))
                    .set_body_json(serde_json::json!({
                        "choices": [{ "message": { "content": "terlambat" } }]
                    })),
            )
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let adapter = PrimaryProvider::with_config("k", server.uri(), 50_000).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy)
            .with_timeout(Duration::from_millis(80));
        let (_handle, mut signal) = cancel_pair();
        let (dtx, _drx) = tokio::sync::mpsc::unbounded_channel();

        let err = runner
            .submit_task_streaming(&adapter, "Halo", &mut signal, dtx)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            SessionError::Provider(ProviderError::Timeout)
        ));
    }

    #[test]
    fn compact_history_preserves_tool_call_and_result_pairing() {
        let dir = tempfile::tempdir().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        runner.history.push_user("Turn 1", vec![]);
        runner
            .history
            .push_assistant("Answer 1", vec![], "openai:gpt-4o-mini");
        runner.history.push_user("Turn 2", vec![]);
        runner.history.push(Message::assistant_with_tools(
            "",
            vec![crate::provider::ToolCall {
                id: "tc1".into(),
                name: "read_file".into(),
                arguments: serde_json::json!({"path": "a.rs"}),
            }],
            vec![],
            "openai:gpt-4o-mini",
        ));
        runner
            .history
            .push(Message::tool_result("tc1", "read_file", "ok"));

        // Asking to keep last 2 messages would naively split between assistant(tool_calls) and tool_result.
        let compacted = runner.compact_history(2);
        assert_eq!(compacted, 2);
        assert_eq!(runner.history.messages()[0].role, Role::System);
        assert_eq!(runner.history.messages()[1].role, Role::User);
        assert_eq!(runner.history.messages()[1].text, "Turn 2");
        assert_eq!(runner.history.messages()[2].role, Role::Assistant);
        assert_eq!(runner.history.messages()[3].role, Role::Tool);
    }

    #[test]
    fn repeated_compact_history_bounds_summary_and_request_ref_includes_pid() {
        let dir = tempfile::tempdir().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);

        let r1 = runner.next_request_ref();
        let pid_prefix = format!("req-{}-", std::process::id());
        assert!(r1.starts_with(&pid_prefix), "expected pid prefix in {r1}");

        for round in 0..25 {
            for j in 0..4 {
                runner.history.push_user(
                    format!("Round {round} message {j} with some detail"),
                    vec![],
                );
            }
            runner.compact_history(2);
        }

        let summary = &runner.history.messages()[0].text;
        assert_eq!(summary.matches("Ringkasan ").count(), 1);
        assert!(summary.lines().count() <= 33);
        assert!(summary.chars().count() <= 4_100);
    }
}
