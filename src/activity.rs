//! Structured progress and timing records for CLI scripting (inspired by REA's `rea_progress`
//! and `rea_timings` JSON-Lines records on stderr).
//!
//! When `--progress` is enabled every phase transition writes one line to stderr:
//! `{"harness_progress":{"version":1,"sequence":1,"ts_ms":...,"phase":"...","agent":"main","message":"..."}}`
//! When `--timings` is enabled a single timing record is written at the end:
//! `{"harness_timings":{"version":1,"total_ms":...,"request_ms":...,"tool_ms":...,"subagent_ms":...,...}}`

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub fn epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProgressRecord {
    pub version: u32,
    pub sequence: u64,
    pub ts_ms: u64,
    pub phase: String,
    pub agent: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<usize>,
    /// Optional structured details for rich activity timelines (tool args, diff stats, output preview).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

/// Emits structured progress events as JSON Lines on stderr when enabled. Thread-safe so it can
/// also be shared with subagent progress callbacks.
pub struct ProgressEmitter {
    enabled: bool,
    sequence: AtomicU64,
    started: Instant,
}

impl ProgressEmitter {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            sequence: AtomicU64::new(0),
            started: Instant::now(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Emits one progress event. `step` is `(current, max)` when the phase belongs to a step loop.
    pub fn emit(
        &self,
        phase: &str,
        agent: &str,
        message: impl Into<String>,
        step: Option<(usize, usize)>,
    ) {
        self.emit_record(phase, agent, message.into(), step, None);
    }

    /// Emits a progress event carrying structured `details` (tool kind, path, diff stats, output preview).
    pub fn emit_details(
        &self,
        phase: &str,
        agent: &str,
        message: impl Into<String>,
        step: Option<(usize, usize)>,
        details: serde_json::Value,
    ) {
        self.emit_record(phase, agent, message.into(), step, Some(details));
    }

    fn emit_record(
        &self,
        phase: &str,
        agent: &str,
        message: String,
        step: Option<(usize, usize)>,
        details: Option<serde_json::Value>,
    ) {
        if !self.enabled {
            return;
        }
        let sequence = self.sequence.fetch_add(1, Ordering::SeqCst) + 1;
        let record = ProgressRecord {
            version: 1,
            sequence,
            ts_ms: epoch_ms(),
            phase: phase.to_string(),
            agent: agent.to_string(),
            message,
            step: step.map(|(cur, _)| cur),
            max_steps: step.map(|(_, max)| max),
            details,
        };
        if let Ok(line) = serde_json::to_string(&serde_json::json!({ "harness_progress": record }))
        {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "{line}");
            let _ = stderr.flush();
        }
    }
}

/// Aggregated wall-clock timings for one CLI run.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Timings {
    pub total_ms: u64,
    pub request_ms: u64,
    pub tool_ms: u64,
    pub subagent_ms: u64,
    pub steps: usize,
    pub tool_calls: usize,
    pub subagent_calls: usize,
}

impl Timings {
    pub fn add_ms(field: &mut u64, elapsed: std::time::Duration) {
        *field = field.saturating_add(elapsed.as_millis() as u64);
    }

    pub fn to_record(&self) -> serde_json::Value {
        serde_json::json!({
            "harness_timings": {
                "version": 1,
                "total_ms": self.total_ms,
                "request_ms": self.request_ms,
                "tool_ms": self.tool_ms,
                "subagent_ms": self.subagent_ms,
                "steps": self.steps,
                "tool_calls": self.tool_calls,
                "subagent_calls": self.subagent_calls,
            }
        })
    }

    pub fn write_stderr(&self) {
        if let Ok(line) = serde_json::to_string(&self.to_record()) {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "{line}");
            let _ = stderr.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_record_has_version_and_all_fields() {
        let t = Timings {
            total_ms: 1200,
            request_ms: 900,
            tool_ms: 200,
            subagent_ms: 100,
            steps: 3,
            tool_calls: 4,
            subagent_calls: 1,
        };
        let rec = t.to_record();
        let inner = &rec["harness_timings"];
        assert_eq!(inner["version"], 1);
        assert_eq!(inner["total_ms"], 1200);
        assert_eq!(inner["request_ms"], 900);
        assert_eq!(inner["tool_ms"], 200);
        assert_eq!(inner["subagent_ms"], 100);
        assert_eq!(inner["steps"], 3);
        assert_eq!(inner["tool_calls"], 4);
        assert_eq!(inner["subagent_calls"], 1);
    }

    #[test]
    fn progress_record_omits_absent_step_fields() {
        let rec = ProgressRecord {
            version: 1,
            sequence: 1,
            ts_ms: 42,
            phase: "request".into(),
            agent: "main".into(),
            message: "kirim".into(),
            step: None,
            max_steps: None,
            details: None,
        };
        let value = serde_json::to_value(&rec).unwrap();
        assert!(value.get("step").is_none());
        assert!(value.get("max_steps").is_none());
        assert!(value.get("details").is_none());
        assert_eq!(value["phase"], "request");
    }
}
