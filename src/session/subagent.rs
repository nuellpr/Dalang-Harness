use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::context::policy::ContextPolicy;
use crate::provider::{Message, ModelRef, ProviderAdapter};
use crate::session::run::{CancelSignal, SessionRunner};
use crate::tools::{
    build_agent_system_prompt_with_files, classify_tool, exec_readonly_tool,
    readonly_research_tool_definitions, AgentMode, ToolKind,
};

/// OpenCode parity: subagents have no step cap by default (`0` = unlimited); callers may pass
/// an explicit `max_steps` (positive integer) to bound the loop.
pub const DEFAULT_SUBAGENT_MAX_STEPS: usize = 0;
pub const MAX_SUBAGENT_TASK_CHARS: usize = 8_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SubagentPhase {
    Thinking,
    Streaming,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubagentProgress {
    pub phase: SubagentPhase,
    pub step: usize,
    pub max_steps: usize,
    pub detail: String,
    pub streamed_chars: usize,
    pub tool_calls: usize,
}

pub type SubagentProgressFn = Arc<dyn Fn(SubagentProgress) + Send + Sync>;

/// Parsed arguments for the `delegate_task` tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegateTaskArgs {
    pub task: String,
    pub label: String,
    pub max_steps: usize,
}

pub fn parse_delegate_task_args(args: &serde_json::Value) -> Result<DelegateTaskArgs, String> {
    let task = args
        .get("task")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Error: argumen 'task' wajib diisi dan tidak boleh kosong.".to_string())?;
    if task.chars().count() > MAX_SUBAGENT_TASK_CHARS {
        return Err(format!(
            "Error: 'task' melebihi batas {MAX_SUBAGENT_TASK_CHARS} karakter."
        ));
    }
    let label = args
        .get("label")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(32).collect::<String>())
        .unwrap_or_else(|| default_label(task));
    let max_steps = args
        .get("max_steps")
        .and_then(|v| v.as_u64())
        .map(|n| n.max(1) as usize)
        .unwrap_or(DEFAULT_SUBAGENT_MAX_STEPS);
    Ok(DelegateTaskArgs {
        task: task.to_string(),
        label,
        max_steps,
    })
}

fn default_label(task: &str) -> String {
    let first: String = task
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ");
    let clipped: String = first.chars().take(28).collect();
    if clipped.is_empty() {
        "subagent".into()
    } else {
        clipped
    }
}

/// Short human-readable summary of a read-only tool call for monitor/activity messages.
pub fn tool_call_brief(name: &str, args: &serde_json::Value) -> String {
    match name {
        "list_files" => {
            let p = args
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(".");
            format!("list_files({p})")
        }
        "read_file" => format!(
            "read_file({})",
            args.get("path").and_then(|v| v.as_str()).unwrap_or("?")
        ),
        "search_files" => format!(
            "search_files({})",
            args.get("query").and_then(|v| v.as_str()).unwrap_or("?")
        ),
        "git_diff" => {
            let staged = args
                .get("staged")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if staged {
                "git_diff(--staged)".into()
            } else {
                "git_diff".into()
            }
        }
        other => other.to_string(),
    }
}

fn subagent_preamble(policy: &ContextPolicy) -> String {
    let files = policy.discover_project_files();
    let base = build_agent_system_prompt_with_files(policy, AgentMode::Plan, &files);
    format!(
        "{base}\n\n=== PERAN SUBAGENT RISET (READ-ONLY) ===\n\
         Kamu adalah subagent riset yang dijalankan oleh agen utama. Tugasmu menjawab satu pertanyaan \
         spesifik secara mandiri memakai tool read-only (list_files, read_file, search_files, git_status, \
         git_diff). Jangan mengedit file, menjalankan shell, atau meminta persetujuan. Setelah investigasi \
         selesai, balas dengan ringkasan padat berisi temuan, path file + nomor baris pendukung, dan \
         ketidakpastian bila ada. Jawab dalam bahasa yang sama dengan tugas."
    )
}

/// Runs a bounded, read-only research subagent: a fresh conversation with its own history, limited
/// to read-only built-in tools and `max_steps` model/tool iterations. It cannot edit files, run
/// shell commands, call MCP tools, or delegate recursively.
pub async fn run_readonly_subagent(
    adapter: &dyn ProviderAdapter,
    model: ModelRef,
    policy: ContextPolicy,
    task: &str,
    max_steps: usize,
    cancel: &mut CancelSignal,
    on_progress: SubagentProgressFn,
) -> Result<String, String> {
    let mut runner = SessionRunner::new(model, policy);
    runner.system_preamble = Some(subagent_preamble(&runner.policy));
    runner
        .history
        .push_user(task.to_string(), runner.policy.granted_paths());
    let tools = readonly_research_tool_definitions();
    let mut last_text = String::new();
    let mut streamed_chars = 0usize;
    let mut tool_calls_total = 0usize;

    for step in 1..usize::MAX {
        if max_steps > 0 && step > max_steps {
            break;
        }
        if cancel.is_cancelled() {
            return Err("Subagent dibatalkan oleh pengguna.".into());
        }
        let step_detail = if max_steps > 0 {
            format!("Mengirim langkah {step}/{max_steps} ke model")
        } else {
            format!("Mengirim langkah {step} ke model")
        };
        on_progress(SubagentProgress {
            phase: SubagentPhase::Thinking,
            step,
            max_steps,
            detail: step_detail,
            streamed_chars,
            tool_calls: tool_calls_total,
        });
        let (delta_tx, mut delta_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let resp = runner
            .submit_agent_step_streaming(adapter, tools.clone(), cancel, delta_tx)
            .await
            .map_err(|e| format!("Subagent gagal: {e}"))?;
        while let Ok(delta) = delta_rx.try_recv() {
            streamed_chars += delta.chars().count();
        }

        if resp.native_tool_calls.is_empty() {
            let text = resp.text.trim().to_string();
            on_progress(SubagentProgress {
                phase: SubagentPhase::Streaming,
                step,
                max_steps,
                detail: format!("Selesai ({streamed_chars} karakter)"),
                streamed_chars,
                tool_calls: tool_calls_total,
            });
            return Ok(if text.is_empty() {
                "(subagent tidak menghasilkan jawaban)".to_string()
            } else {
                text
            });
        }

        let mut assistant_msg = Message::assistant_with_tools(
            resp.text.clone(),
            resp.native_tool_calls.clone(),
            Vec::new(),
            resp.model_ref.clone(),
        );
        assistant_msg.thinking_blocks = resp.thinking_blocks.clone();
        if !resp.text.trim().is_empty() {
            last_text = resp.text.trim().to_string();
        }
        runner.history.push(assistant_msg);

        for tc in resp.native_tool_calls {
            tool_calls_total += 1;
            let output = if tc.name == "delegate_task"
                || !matches!(classify_tool(&tc.name), ToolKind::ReadOnly)
            {
                format!(
                    "Error: tool '{}' tidak diizinkan di subagent read-only.",
                    tc.name
                )
            } else {
                let brief = tool_call_brief(&tc.name, &tc.arguments);
                on_progress(SubagentProgress {
                    phase: SubagentPhase::Tool,
                    step,
                    max_steps,
                    detail: format!("Menjalankan {brief}"),
                    streamed_chars,
                    tool_calls: tool_calls_total,
                });
                let mut p = runner.policy.clone();
                let mut s = runner.last_snapshots.clone();
                let name = tc.name.clone();
                let args = tc.arguments.clone();
                match tokio::task::spawn_blocking(move || {
                    let out = exec_readonly_tool(&mut p, &mut s, &name, &args);
                    (out, p, s)
                })
                .await
                {
                    Ok((out, p, s)) => {
                        runner.policy = p;
                        runner.last_snapshots = s;
                        out
                    }
                    Err(err) => format!("Error: tool gagal dijalankan: {err}"),
                }
            };
            runner
                .history
                .push(Message::tool_result(tc.id, tc.name, output));
        }
    }

    if max_steps > 0 {
        if last_text.is_empty() {
            Err(format!(
                "Subagent mencapai batas {max_steps} langkah tanpa jawaban akhir."
            ))
        } else {
            Ok(format!(
                "{last_text}\n\n_(subagent mencapai batas {max_steps} langkah)_"
            ))
        }
    } else if last_text.is_empty() {
        Err("Subagent selesai tanpa jawaban akhir.".to_string())
    } else {
        Ok(last_text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{ProviderError, ProviderRequest, ProviderResponse, TokenUsage, ToolCall};
    use crate::session::run::cancel_pair;
    use std::sync::Mutex;

    #[test]
    fn parses_delegate_args_with_defaults_and_limits() {
        let parsed = parse_delegate_task_args(&serde_json::json!({"task": "  audit modul auth  "}))
            .expect("valid args");
        assert_eq!(parsed.task, "audit modul auth");
        assert_eq!(parsed.label, "audit modul auth");
        assert_eq!(parsed.max_steps, DEFAULT_SUBAGENT_MAX_STEPS);
        assert_eq!(
            parsed.max_steps, 0,
            "default subagent is unlimited like opencode"
        );

        let parsed = parse_delegate_task_args(&serde_json::json!({
            "task": "cari parser",
            "label": "cari-parser",
            "max_steps": 999
        }))
        .unwrap();
        assert_eq!(parsed.label, "cari-parser");
        assert_eq!(
            parsed.max_steps, 999,
            "explicit max_steps is honored without clamp"
        );

        assert!(parse_delegate_task_args(&serde_json::json!({})).is_err());
        assert!(parse_delegate_task_args(&serde_json::json!({"task": "   "})).is_err());
    }

    struct ScriptedAdapter {
        replies: Mutex<Vec<ProviderResponse>>,
    }

    #[async_trait::async_trait]
    impl ProviderAdapter for ScriptedAdapter {
        fn provider_name(&self) -> &str {
            "scripted"
        }

        async fn send(
            &self,
            _request: &ProviderRequest,
        ) -> Result<ProviderResponse, ProviderError> {
            let mut replies = self.replies.lock().unwrap();
            if replies.is_empty() {
                return Err(ProviderError::InvalidResponse("habis".into()));
            }
            Ok(replies.remove(0))
        }
    }

    fn response(text: &str, tool_calls: Vec<ToolCall>) -> ProviderResponse {
        ProviderResponse {
            request_ref: "req-test".into(),
            model_ref: "scripted:m".into(),
            text: text.into(),
            proposals: vec![],
            tool_calls: vec![],
            native_tool_calls: tool_calls,
            usage: TokenUsage::default(),
            thinking_blocks: vec![],
        }
    }

    #[tokio::test]
    async fn subagent_runs_readonly_tool_loop_and_returns_summary() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("hello.txt"), "halo subagent\n").unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let adapter = ScriptedAdapter {
            replies: Mutex::new(vec![
                response(
                    "",
                    vec![ToolCall {
                        id: "call_1".into(),
                        name: "read_file".into(),
                        arguments: serde_json::json!({"path": "hello.txt"}),
                    }],
                ),
                response("Ringkasan: hello.txt berisi sapaan.", vec![]),
            ]),
        };
        let (_handle, mut cancel) = cancel_pair();
        let seen = Arc::new(Mutex::new(Vec::<SubagentProgress>::new()));
        let seen_clone = seen.clone();
        let progress: SubagentProgressFn = Arc::new(move |p| {
            seen_clone.lock().unwrap().push(p);
        });
        let out = run_readonly_subagent(
            &adapter,
            ModelRef::new("scripted", "m"),
            policy,
            "baca hello.txt",
            4,
            &mut cancel,
            progress,
        )
        .await
        .expect("subagent result");
        assert!(out.contains("Ringkasan: hello.txt berisi sapaan."));
        let events = seen.lock().unwrap();
        assert!(events
            .iter()
            .any(|e| e.phase == SubagentPhase::Tool && e.detail.contains("read_file(hello.txt)")));
        assert!(events.iter().any(|e| e.step == 2));
    }

    #[tokio::test]
    async fn subagent_rejects_non_readonly_tool_calls_and_respects_step_limit() {
        let dir = tempfile::tempdir().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let adapter = ScriptedAdapter {
            replies: Mutex::new(vec![
                response(
                    "",
                    vec![ToolCall {
                        id: "call_bad".into(),
                        name: "run_command".into(),
                        arguments: serde_json::json!({"command": "rm -rf /"}),
                    }],
                ),
                response(
                    "",
                    vec![ToolCall {
                        id: "call_2".into(),
                        name: "list_files".into(),
                        arguments: serde_json::json!({}),
                    }],
                ),
            ]),
        };
        let (_handle, mut cancel) = cancel_pair();
        let progress: SubagentProgressFn = Arc::new(|_| {});
        let err = run_readonly_subagent(
            &adapter,
            ModelRef::new("scripted", "m"),
            policy,
            "coba tool terlarang",
            2,
            &mut cancel,
            progress,
        )
        .await
        .unwrap_err();
        assert!(err.contains("batas 2 langkah"));
    }
}
