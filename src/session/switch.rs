use crate::provider::{ModelRef, ProviderAdapter, ProviderError, ProviderResponse, ToolDefinition};
use crate::session::run::{CancelSignal, SessionError, SessionRunner};
use crate::tools::builtin_tool_definitions;

/// Confirmation details presented to the user before switching models/providers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchConfirmation {
    pub from_model: ModelRef,
    pub to_model: ModelRef,
    pub cross_provider: bool,
    pub history_message_count: usize,
    pub estimated_history_chars: usize,
    pub target_max_chars: usize,
    pub may_contain_file_excerpts: bool,
    pub granted_files: Vec<String>,
}

impl SwitchConfirmation {
    pub fn exceeds_target_capacity(&self) -> bool {
        self.estimated_history_chars > self.target_max_chars
    }

    pub fn warning_text(&self) -> String {
        let mut msg = format!(
            "Perpindahan model: {} -> {}\nJumlah pesan riwayat yang akan dikirim: {} (~{} karakter, batas tujuan: {}).",
            self.from_model,
            self.to_model,
            self.history_message_count,
            self.estimated_history_chars,
            self.target_max_chars
        );
        if self.cross_provider {
            msg.push_str(
                "\nPERINGATAN PRIVASI: Anda berpindah ke penyedia berbeda. Riwayat sesi dapat memuat kutipan file, bukan hanya pesan pengguna.",
            );
        }
        if !self.granted_files.is_empty() {
            msg.push_str(&format!(
                "\nFile konteks aktif saat ini: {}",
                self.granted_files.join(", ")
            ));
        }
        if self.exceeds_target_capacity() {
            msg.push_str("\nPERINGATAN KAPASITAS: Riwayat melebihi kapasitas model tujuan. Persempit konteks sebelum melanjutkan.");
        }
        msg
    }
}

/// Estimates total character footprint of tool definitions matching `ProviderRequest::estimated_chars`.
pub fn estimate_tool_definitions_chars(tools: &[ToolDefinition]) -> usize {
    tools
        .iter()
        .map(|t| {
            t.name.chars().count()
                + t.description.chars().count()
                + t.parameters.to_string().chars().count()
        })
        .sum()
}

/// Builds the confirmation summary without mutating session state or sending network traffic.
/// Accounts for built-in tool definitions so capacity warnings are realistic.
pub fn prepare_model_switch(
    runner: &SessionRunner,
    target_model: ModelRef,
    target_adapter: &dyn ProviderAdapter,
) -> Result<SwitchConfirmation, crate::context::policy::PolicyError> {
    let tools = builtin_tool_definitions();
    prepare_model_switch_with_extras(runner, target_model, target_adapter, &tools, None)
}

/// Builds the confirmation summary accounting for explicit `active_tools` and an optional `follow_up_task`.
pub fn prepare_model_switch_with_extras(
    runner: &SessionRunner,
    target_model: ModelRef,
    target_adapter: &dyn ProviderAdapter,
    active_tools: &[ToolDefinition],
    follow_up_task: Option<&str>,
) -> Result<SwitchConfirmation, crate::context::policy::PolicyError> {
    let cross_provider = runner.active_model.provider != target_model.provider;
    let preamble_chars = runner
        .system_preamble
        .as_ref()
        .map_or(0, |s| s.chars().count());
    let snaps = runner.policy.read_all_granted()?;
    let context_chars: usize = snaps
        .iter()
        .map(|s| s.relative_path.chars().count() + s.content.chars().count())
        .sum();
    let tool_chars = estimate_tool_definitions_chars(active_tools);
    let task_chars = follow_up_task.map_or(0, |t| t.trim().chars().count());
    Ok(SwitchConfirmation {
        from_model: runner.active_model.clone(),
        to_model: target_model,
        cross_provider,
        history_message_count: runner.history.len(),
        estimated_history_chars: runner.history.estimated_chars()
            + preamble_chars
            + context_chars
            + tool_chars
            + task_chars,
        target_max_chars: target_adapter.max_context_chars(),
        may_contain_file_excerpts: runner.history.may_contain_file_excerpts(),
        granted_files: runner.policy.granted_paths(),
    })
}

/// Applies a prepared model switch if and only if the user explicitly confirmed it.
/// Cancelling leaves `runner.active_model` and `runner.history` intact.
pub fn apply_model_switch(
    runner: &mut SessionRunner,
    confirmation: &SwitchConfirmation,
    user_confirmed: bool,
) -> Result<bool, SessionError> {
    if !user_confirmed {
        return Ok(false);
    }
    if confirmation.exceeds_target_capacity() {
        return Err(SessionError::Provider(
            ProviderError::ContextLimitExceeded {
                estimated_chars: confirmation.estimated_history_chars,
                max_chars: confirmation.target_max_chars,
            },
        ));
    }
    if runner.active_model != confirmation.to_model {
        runner.active_effort = None;
    }
    runner.active_model = confirmation.to_model.clone();
    Ok(true)
}

/// Switches model after explicit confirmation and continues the session with `follow_up_task`.
/// If `user_confirmed` is false, returns `Ok(None)` without contacting `target_adapter` or clearing history.
pub async fn switch_and_continue(
    runner: &mut SessionRunner,
    target_model: ModelRef,
    target_adapter: &dyn ProviderAdapter,
    follow_up_task: &str,
    user_confirmed: bool,
    cancel: &mut CancelSignal,
) -> Result<Option<ProviderResponse>, SessionError> {
    let prev_model = runner.active_model.clone();
    let prev_effort = runner.active_effort;
    let tools = builtin_tool_definitions();
    let confirmation = prepare_model_switch_with_extras(
        runner,
        target_model,
        target_adapter,
        &tools,
        Some(follow_up_task),
    )?;
    if !apply_model_switch(runner, &confirmation, user_confirmed)? {
        return Ok(None);
    }
    match runner
        .submit_task(target_adapter, follow_up_task, cancel)
        .await
    {
        Ok(response) => Ok(Some(response)),
        Err(err) => {
            runner.active_model = prev_model;
            runner.active_effort = prev_effort;
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::policy::ContextPolicy;
    use crate::provider::secondary::SecondaryProvider;

    #[test]
    fn cancelling_switch_preserves_model_and_history() {
        let dir = tempfile::tempdir().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        runner.history.push_user("Tugas awal", vec!["a.rs".into()]);
        runner
            .history
            .push_assistant("Jawaban awal", vec![], "openai:gpt-4o-mini");

        let secondary = SecondaryProvider::with_config("k", "http://127.0.0.1:9", 10_000).unwrap();
        let conf = prepare_model_switch(
            &runner,
            ModelRef::new("anthropic", "claude-3-5-sonnet"),
            &secondary,
        )
        .unwrap();
        assert!(conf.cross_provider);
        assert!(conf.may_contain_file_excerpts);
        assert!(conf.warning_text().contains("kutipan file"));

        let applied = apply_model_switch(&mut runner, &conf, false).unwrap();
        assert!(!applied);
        assert_eq!(runner.active_model.as_id(), "openai:gpt-4o-mini");
        assert_eq!(runner.history.len(), 2);
    }

    #[test]
    fn prepare_model_switch_accounts_for_tools_and_follow_up_task() {
        let dir = tempfile::tempdir().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        runner.history.push_user("Short", vec![]);

        let tools = builtin_tool_definitions();
        let tool_chars = estimate_tool_definitions_chars(&tools);
        assert!(tool_chars > 0);

        let small_adapter =
            SecondaryProvider::with_config("k", "http://127.0.0.1:9", tool_chars + 20).unwrap();
        let conf_ok = prepare_model_switch(
            &runner,
            ModelRef::new("anthropic", "claude-3-5-sonnet"),
            &small_adapter,
        )
        .unwrap();
        assert!(conf_ok.estimated_history_chars >= tool_chars + 5);
        assert!(!conf_ok.exceeds_target_capacity());

        let long_follow_up = "x".repeat(100);
        let conf_over = prepare_model_switch_with_extras(
            &runner,
            ModelRef::new("anthropic", "claude-3-5-sonnet"),
            &small_adapter,
            &tools,
            Some(&long_follow_up),
        )
        .unwrap();
        assert!(conf_over.exceeds_target_capacity());
    }
}
