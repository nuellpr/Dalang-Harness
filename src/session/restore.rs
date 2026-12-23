use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::context::policy::{ContextPolicy, PolicyError};
use crate::display_root;
use crate::provider::{
    ConversationHistory, DiffDecisionRecord, FileProposal, Message, ModelRef, ProviderError,
    ReasoningEffort, Role, ToolCall,
};
use crate::session::run::SessionRunner;

const MIGRATION_001_SESSIONS: &str = include_str!("../../migrations/001_sessions.sql");
const MIGRATION_003_USAGE_PRESERVE: &str = include_str!("../../migrations/003_usage_preserve.sql");

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("Kesalahan database lokal: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("Kesalahan serialisasi pesan: {0}")]
    Serde(#[from] serde_json::Error),

    #[error(transparent)]
    Policy(#[from] PolicyError),

    #[error(transparent)]
    Provider(#[from] ProviderError),

    #[error("Kesalahan I/O database: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedSessionMeta {
    pub project_id: i64,
    pub session_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: i64,
    pub updated_at: String,
    pub message_count: usize,
    pub preview: String,
}

#[derive(Debug)]
pub struct RestoredSession {
    pub project_id: i64,
    pub session_id: i64,
    pub runner: SessionRunner,
}

#[derive(Debug, Serialize, Deserialize)]
struct MessageContentJson {
    text: String,
    #[serde(default)]
    context_paths: Vec<String>,
    #[serde(default)]
    proposals: Vec<FileProposal>,
    #[serde(default)]
    decisions: Vec<DiffDecisionRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    thinking_blocks: Vec<serde_json::Value>,
}

/// Portable session bundle schema (REA-style evidence/session bundle): a single JSON file with
/// everything needed to restore a conversation on another machine or project checkout.
pub const SESSION_BUNDLE_SCHEMA: &str = "harness.session.bundle.v1";
/// Legacy bundle schema emitted by Dalang Harness <= 0.1.1 (still accepted on import).
pub const LEGACY_SESSION_BUNDLE_SCHEMA: &str = "dalang.session.bundle.v1";
pub const MAX_BUNDLE_MESSAGES: usize = 10_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionBundle {
    pub schema: String,
    pub exported_at_epoch_secs: u64,
    pub project_root: String,
    pub model_ref: String,
    #[serde(default)]
    pub active_effort: Option<String>,
    #[serde(default)]
    pub granted_paths: Vec<String>,
    pub messages: Vec<Message>,
}

/// Local SQLite store for project-scoped sessions, model preferences, and read grants.
pub struct SessionStore {
    conn: Connection,
    applied_migrations: RefCell<HashSet<String>>,
}

impl SessionStore {
    pub fn open(db_path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    // Session DB may contain file excerpts; keep the state directory private.
                    let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
                }
            }
        }
        let conn = Connection::open(db_path)?;
        let store = Self::init(conn)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for suffix in ["", "-wal", "-shm"] {
                let mut os = db_path.as_os_str().to_os_string();
                os.push(suffix);
                let path = std::path::PathBuf::from(os);
                if path.exists() {
                    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
                }
            }
        }
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> Result<Self, StoreError> {
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS _dalang_migrations (
                 name TEXT PRIMARY KEY,
                 applied_at TEXT NOT NULL
             );",
        )?;
        let store = Self {
            conn,
            applied_migrations: RefCell::new(HashSet::new()),
        };
        store.apply_migration("001_sessions", MIGRATION_001_SESSIONS)?;
        store.ensure_session_effort_column()?;
        Ok(store)
    }

    fn ensure_session_effort_column(&self) -> Result<(), StoreError> {
        let mut stmt = self.conn.prepare("PRAGMA table_info(session)")?;
        let has_col = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(Result::ok)
            .any(|name| name == "active_effort");
        if !has_col {
            self.conn
                .execute("ALTER TABLE session ADD COLUMN active_effort TEXT NULL", [])?;
        }
        Ok(())
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Idempotently applies a named SQL migration script inside an IMMEDIATE transaction.
    pub fn apply_migration(&self, name: &str, sql: &str) -> Result<(), StoreError> {
        if self.applied_migrations.borrow().contains(name) {
            return Ok(());
        }
        self.conn.execute_batch("BEGIN IMMEDIATE;")?;
        let res = (|| -> Result<(), StoreError> {
            let already: Option<String> = self
                .conn
                .query_row(
                    "SELECT name FROM _dalang_migrations WHERE name = ?1",
                    params![name],
                    |row| row.get(0),
                )
                .optional()?;
            if already.is_some() {
                return Ok(());
            }
            self.conn.execute_batch(sql)?;
            self.conn.execute(
                "INSERT INTO _dalang_migrations (name, applied_at) VALUES (?1, datetime('now'))",
                params![name],
            )?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.conn.execute_batch("COMMIT;")?;
                self.applied_migrations
                    .borrow_mut()
                    .insert(name.to_string());
                Ok(())
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK;");
                Err(e)
            }
        }
    }

    /// Saves the project's canonical root, active model preference, read grants, session, and messages.
    pub fn save_session(
        &mut self,
        runner: &SessionRunner,
        existing_session_id: Option<i64>,
    ) -> Result<SavedSessionMeta, StoreError> {
        let root_key = display_root(runner.policy.root());
        let model_id = runner.active_model.as_id();
        let grants = runner.policy.granted_paths();

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

        tx.execute(
            "INSERT INTO project (root, model_ref) VALUES (?1, ?2)
             ON CONFLICT(root) DO UPDATE SET model_ref = excluded.model_ref",
            params![root_key, model_id],
        )?;

        let project_id: i64 = tx.query_row(
            "SELECT id FROM project WHERE root = ?1",
            params![root_key],
            |row| row.get(0),
        )?;

        tx.execute(
            "DELETE FROM file_grant WHERE project_id = ?1",
            params![project_id],
        )?;
        for rel in grants {
            tx.execute(
                "INSERT INTO file_grant (project_id, relative_path) VALUES (?1, ?2)",
                params![project_id, rel],
            )?;
        }

        let effort_str = runner.active_effort.map(|e| e.as_str());
        let session_id = match existing_session_id {
            Some(sid) => {
                let updated = tx.execute(
                    "UPDATE session SET updated_at = datetime('now'), active_effort = ?3 WHERE id = ?1 AND project_id = ?2",
                    params![sid, project_id, effort_str],
                )?;
                if updated > 0 {
                    sid
                } else {
                    tx.execute(
                        "INSERT INTO session (project_id, updated_at, active_effort) VALUES (?1, datetime('now'), ?2)",
                        params![project_id, effort_str],
                    )?;
                    tx.last_insert_rowid()
                }
            }
            None => {
                tx.execute(
                    "INSERT INTO session (project_id, updated_at, active_effort) VALUES (?1, datetime('now'), ?2)",
                    params![project_id, effort_str],
                )?;
                tx.last_insert_rowid()
            }
        };

        let mut desired: Vec<(String, String, Option<String>)> =
            Vec::with_capacity(runner.history.len());
        for msg in runner.history.messages() {
            let content = MessageContentJson {
                text: msg.text.clone(),
                context_paths: msg.context_paths.clone(),
                proposals: msg.proposals.clone(),
                decisions: msg.decisions.clone(),
                tool_calls: msg.tool_calls.clone(),
                tool_call_id: msg.tool_call_id.clone(),
                tool_name: msg.tool_name.clone(),
                thinking_blocks: msg.thinking_blocks.clone(),
            };
            let content_json = serde_json::to_string(&content)?;
            desired.push((
                msg.role.as_str().to_string(),
                content_json,
                msg.model_ref.clone(),
            ));
        }

        let existing: Vec<(String, String, Option<String>)> = {
            let mut stmt = tx.prepare(
                "SELECT role, content_json, model_ref FROM message WHERE session_id = ?1 ORDER BY id ASC",
            )?;
            let rows = stmt.query_map(params![session_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };

        let is_append_prefix = existing.len() <= desired.len()
            && existing
                .iter()
                .zip(desired.iter())
                .all(|(old, new)| old == new);

        let to_insert = if is_append_prefix {
            &desired[existing.len()..]
        } else {
            tx.execute(
                "DELETE FROM message WHERE session_id = ?1",
                params![session_id],
            )?;
            &desired[..]
        };

        for (role, content_json, model_ref) in to_insert {
            tx.execute(
                "INSERT INTO message (session_id, role, content_json, model_ref) VALUES (?1, ?2, ?3, ?4)",
                params![session_id, role, content_json, model_ref],
            )?;
        }

        tx.commit()?;
        Ok(SavedSessionMeta {
            project_id,
            session_id,
        })
    }

    /// Attaches diff review decisions to the latest assistant message and persists them.
    pub fn record_diff_decisions(
        &mut self,
        runner: &mut SessionRunner,
        session_id: i64,
        decisions: Vec<DiffDecisionRecord>,
    ) -> Result<SavedSessionMeta, StoreError> {
        if let Some(last_assistant) = runner
            .history
            .messages_mut()
            .iter_mut()
            .rev()
            .find(|m| m.role == Role::Assistant)
        {
            last_assistant.decisions = decisions;
        }
        self.save_session(runner, Some(session_id))
    }

    /// Looks up the stored project ID for `project_root` without restoring any session.
    pub fn project_id_for_root(&self, project_root: &Path) -> Result<Option<i64>, StoreError> {
        let policy = ContextPolicy::new(project_root)?;
        let root_key = display_root(policy.root());
        self.conn
            .query_row(
                "SELECT id FROM project WHERE root = ?1",
                params![root_key],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    /// Restores the latest session, last model, and validated read grants for `project_root`.
    /// Old proposals stored in history are never automatically applied on restore.
    pub fn restore_latest(
        &self,
        project_root: &Path,
    ) -> Result<Option<RestoredSession>, StoreError> {
        let policy = ContextPolicy::new(project_root)?;
        let root_key = display_root(policy.root());
        let latest_id: Option<i64> = self
            .conn
            .query_row(
                "SELECT s.id FROM session s
                 INNER JOIN project p ON p.id = s.project_id
                 WHERE p.root = ?1
                 ORDER BY s.updated_at DESC, s.id DESC LIMIT 1",
                params![root_key],
                |row| row.get(0),
            )
            .optional()?;
        match latest_id {
            Some(sid) => self.restore_by_id(project_root, sid),
            None => Ok(None),
        }
    }

    /// Restores a specific session by ID for `project_root` (enforcing project isolation).
    pub fn restore_by_id(
        &self,
        project_root: &Path,
        session_id: i64,
    ) -> Result<Option<RestoredSession>, StoreError> {
        let mut policy = ContextPolicy::new(project_root)?;
        let root_key = display_root(policy.root());

        let project_row: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT id, model_ref FROM project WHERE root = ?1",
                params![root_key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;

        let Some((project_id, model_ref_str)) = project_row else {
            return Ok(None);
        };

        let session_row: Option<(i64, Option<String>)> = self
            .conn
            .query_row(
                "SELECT id, active_effort FROM session WHERE id = ?1 AND project_id = ?2",
                params![session_id, project_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((_, effort_opt)) = session_row else {
            return Ok(None);
        };

        let model_ref = ModelRef::parse(&model_ref_str)?;

        let mut grant_stmt = self.conn.prepare(
            "SELECT relative_path FROM file_grant WHERE project_id = ?1 ORDER BY relative_path ASC",
        )?;
        let grant_rows =
            grant_stmt.query_map(params![project_id], |row| row.get::<_, String>(0))?;
        for row in grant_rows {
            let rel = row?;
            let _ = policy.grant_file(Path::new(&rel));
        }

        let messages = self.load_messages(session_id)?;

        let mut runner = SessionRunner::new(model_ref, policy);
        runner.active_effort = effort_opt
            .as_deref()
            .and_then(|s| ReasoningEffort::parse(s).ok());
        runner.history = ConversationHistory::from_messages(messages);

        Ok(Some(RestoredSession {
            project_id,
            session_id,
            runner,
        }))
    }

    /// Reads all persisted messages for a session in chronological order.
    fn load_messages(&self, session_id: i64) -> Result<Vec<Message>, StoreError> {
        let mut msg_stmt = self.conn.prepare(
            "SELECT role, content_json, model_ref FROM message WHERE session_id = ?1 ORDER BY id ASC",
        )?;
        let msg_rows = msg_stmt.query_map(params![session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;

        let mut messages = Vec::new();
        for row in msg_rows {
            let (role_str, content_json, model_ref) = row?;
            let role = Role::parse(&role_str)?;
            let parsed: MessageContentJson = serde_json::from_str(&content_json)?;
            messages.push(Message {
                role,
                text: parsed.text,
                context_paths: parsed.context_paths,
                proposals: parsed.proposals,
                decisions: parsed.decisions,
                model_ref,
                tool_calls: parsed.tool_calls,
                tool_call_id: parsed.tool_call_id,
                tool_name: parsed.tool_name,
                thinking_blocks: parsed.thinking_blocks,
            });
        }
        Ok(messages)
    }

    /// Exports a session (latest when `session_id` is `None`) as a portable JSON bundle.
    pub fn export_session_bundle(
        &self,
        project_root: &Path,
        session_id: Option<i64>,
    ) -> Result<SessionBundle, StoreError> {
        let policy = ContextPolicy::new(project_root)?;
        let root_key = display_root(policy.root());
        let project_row: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT id, model_ref FROM project WHERE root = ?1",
                params![root_key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((project_id, model_ref)) = project_row else {
            return Err(StoreError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "Proyek ini belum memiliki sesi tersimpan untuk diekspor.",
            )));
        };
        let sid: i64 = match session_id {
            Some(id) => {
                let exists: Option<i64> = self
                    .conn
                    .query_row(
                        "SELECT id FROM session WHERE id = ?1 AND project_id = ?2",
                        params![id, project_id],
                        |row| row.get(0),
                    )
                    .optional()?;
                if exists.is_none() {
                    return Err(StoreError::Io(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("Sesi #{id} tidak ditemukan untuk proyek ini."),
                    )));
                }
                id
            }
            None => self
                .conn
                .query_row(
                    "SELECT id FROM session WHERE project_id = ?1 ORDER BY updated_at DESC, id DESC LIMIT 1",
                    params![project_id],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| {
                    StoreError::Io(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "Belum ada sesi tersimpan untuk proyek ini.",
                    ))
                })?,
        };
        let active_effort: Option<String> = self
            .conn
            .query_row(
                "SELECT active_effort FROM session WHERE id = ?1",
                params![sid],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let mut grant_stmt = self.conn.prepare(
            "SELECT relative_path FROM file_grant WHERE project_id = ?1 ORDER BY relative_path ASC",
        )?;
        let granted_paths: Vec<String> = grant_stmt
            .query_map(params![project_id], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        let messages = self.load_messages(sid)?;
        let exported_at_epoch_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Ok(SessionBundle {
            schema: SESSION_BUNDLE_SCHEMA.to_string(),
            exported_at_epoch_secs,
            project_root: root_key,
            model_ref,
            active_effort,
            granted_paths,
            messages,
        })
    }

    /// Imports a validated bundle into `project_root` as a new session (always a fresh row, so the
    /// imported conversation never overwrites an existing local session).
    pub fn import_session_bundle(
        &mut self,
        project_root: &Path,
        bundle: &SessionBundle,
    ) -> Result<SavedSessionMeta, StoreError> {
        if bundle.schema != SESSION_BUNDLE_SCHEMA && bundle.schema != LEGACY_SESSION_BUNDLE_SCHEMA {
            return Err(StoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Skema bundel tidak didukung: '{}' (diharapkan '{}').",
                    bundle.schema, SESSION_BUNDLE_SCHEMA
                ),
            )));
        }
        if bundle.messages.len() > MAX_BUNDLE_MESSAGES {
            return Err(StoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Bundel sesi memuat {} pesan (maks {}).",
                    bundle.messages.len(),
                    MAX_BUNDLE_MESSAGES
                ),
            )));
        }
        let mut policy = ContextPolicy::new(project_root)?;
        for rel in &bundle.granted_paths {
            // Grants are re-validated against the current root; missing/sensitive paths are skipped.
            let _ = policy.grant_file(Path::new(rel));
        }
        let model = ModelRef::parse(&bundle.model_ref)?;
        let mut runner = SessionRunner::new(model, policy);
        runner.active_effort = bundle
            .active_effort
            .as_deref()
            .and_then(|s| ReasoningEffort::parse(s).ok());
        runner.history = ConversationHistory::from_messages(bundle.messages.clone());
        self.save_session(&runner, None)
    }

    /// Lists all saved sessions for `project_root`, newest first.
    pub fn list_sessions(&self, project_root: &Path) -> Result<Vec<SessionSummary>, StoreError> {
        let policy = ContextPolicy::new(project_root)?;
        let root_key = display_root(policy.root());
        // `updated_at` is stored in UTC (`datetime('now')`); convert to the machine's local time
        // for display so users do not see timestamps shifted by their UTC offset.
        let mut stmt = self.conn.prepare(
            "SELECT s.id, datetime(s.updated_at, 'localtime'),
                    (SELECT COUNT(*) FROM message m WHERE m.session_id = s.id) AS msg_cnt,
                    (SELECT m.content_json FROM message m WHERE m.session_id = s.id AND m.role = 'user' ORDER BY m.id ASC LIMIT 1) AS first_msg
             FROM session s
             INNER JOIN project p ON p.id = s.project_id
             WHERE p.root = ?1
             ORDER BY s.updated_at DESC, s.id DESC",
        )?;
        let rows = stmt.query_map(params![root_key], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;

        let mut out = Vec::new();
        for row in rows {
            let (id, updated_at, cnt, first_json) = row?;
            let preview = first_json
                .and_then(|j| serde_json::from_str::<MessageContentJson>(&j).ok())
                .map(|c| {
                    c.text
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(72)
                        .collect::<String>()
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "(sesi kosong)".into());
            out.push(SessionSummary {
                id,
                updated_at,
                message_count: cnt.max(0) as usize,
                preview,
            });
        }
        Ok(out)
    }

    pub fn delete_session(
        &mut self,
        project_root: &Path,
        session_id: i64,
    ) -> Result<bool, StoreError> {
        let policy = ContextPolicy::new(project_root)?;
        let root_key = display_root(policy.root());
        let has_usage_event: Option<String> = self
            .conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'usage_event'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if has_usage_event.is_some() {
            self.apply_migration("003_usage_preserve", MIGRATION_003_USAGE_PRESERVE)?;
        }

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let project_id: Option<i64> = tx
            .query_row(
                "SELECT s.project_id
                 FROM session s
                 INNER JOIN project p ON p.id = s.project_id
                 WHERE s.id = ?1 AND p.root = ?2",
                params![session_id, root_key],
                |row| row.get(0),
            )
            .optional()?;
        let Some(pid) = project_id else {
            return Ok(false);
        };

        let has_archive: Option<String> = tx
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'project_archived_usage'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if has_usage_event.is_some() && has_archive.is_some() {
            tx.execute(
                "INSERT INTO project_archived_usage
                    (project_id, archived_known_micro_usd, archived_events, archived_unknown_events, archived_input_tokens, archived_output_tokens)
                 SELECT
                    ?1,
                    COALESCE(SUM(estimated_micro_usd), 0),
                    COUNT(id),
                    COALESCE(SUM(CASE WHEN estimated_micro_usd IS NULL THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(input_tokens), 0),
                    COALESCE(SUM(output_tokens), 0)
                 FROM usage_event
                 WHERE session_id = ?2
                 ON CONFLICT(project_id) DO UPDATE SET
                    archived_known_micro_usd = project_archived_usage.archived_known_micro_usd + excluded.archived_known_micro_usd,
                    archived_events = project_archived_usage.archived_events + excluded.archived_events,
                    archived_unknown_events = project_archived_usage.archived_unknown_events + excluded.archived_unknown_events,
                    archived_input_tokens = project_archived_usage.archived_input_tokens + excluded.archived_input_tokens,
                    archived_output_tokens = project_archived_usage.archived_output_tokens + excluded.archived_output_tokens",
                params![pid, session_id],
            )?;
        }

        let deleted = tx.execute(
            "DELETE FROM session WHERE id = ?1 AND project_id = ?2",
            params![session_id, pid],
        )?;
        tx.commit()?;
        Ok(deleted > 0)
    }

    /// Retains the newest `keep_latest` sessions for `project_root` and deletes older ones.
    pub fn prune_old_sessions(
        &mut self,
        project_root: &Path,
        keep_latest: usize,
    ) -> Result<usize, StoreError> {
        let sessions = self.list_sessions(project_root)?;
        if sessions.len() <= keep_latest {
            return Ok(0);
        }
        let mut removed = 0;
        for old in &sessions[keep_latest..] {
            if self.delete_session(project_root, old.id)? {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_restores_session_for_project_root() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.rs"), "fn main() {}\n").unwrap();

        let mut policy = ContextPolicy::new(dir.path()).unwrap();
        policy.grant_file(Path::new("main.rs")).unwrap();

        let mut runner =
            SessionRunner::new(ModelRef::new("anthropic", "claude-3-5-sonnet"), policy);
        runner
            .history
            .push_user("Rapikan main.rs", vec!["main.rs".into()]);
        runner
            .history
            .push_assistant("Siap dirapikan", vec![], "anthropic:claude-3-5-sonnet");

        let mut store = SessionStore::open_in_memory().unwrap();
        let meta = store.save_session(&runner, None).unwrap();

        let restored = store
            .restore_latest(dir.path())
            .unwrap()
            .expect("restored session");
        assert_eq!(restored.session_id, meta.session_id);
        assert_eq!(
            restored.runner.active_model.as_id(),
            "anthropic:claude-3-5-sonnet"
        );
        assert_eq!(restored.runner.policy.granted_paths(), vec!["main.rs"]);
        assert_eq!(restored.runner.history.len(), 2);
    }

    #[test]
    fn lists_restores_by_id_and_prunes_old_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_in_memory().unwrap();

        for i in 1..=3 {
            let policy = ContextPolicy::new(dir.path()).unwrap();
            let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
            runner.history.push_user(format!("Sesi ke-{i}"), vec![]);
            store.save_session(&runner, None).unwrap();
        }

        let list = store.list_sessions(dir.path()).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].preview, "Sesi ke-3");

        let first = store
            .restore_by_id(dir.path(), list[2].id)
            .unwrap()
            .expect("restored first session");
        assert_eq!(first.runner.history.messages()[0].text, "Sesi ke-1");

        let pruned = store.prune_old_sessions(dir.path(), 1).unwrap();
        assert_eq!(pruned, 2);
        assert_eq!(store.list_sessions(dir.path()).unwrap().len(), 1);
    }

    #[test]
    fn enables_wal_mode_and_busy_timeout_on_disk_db() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("wal_test.db");
        let store = SessionStore::open(&db_path).unwrap();
        let mode: String = store
            .conn()
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .unwrap();
        let timeout: i64 = store
            .conn()
            .query_row("PRAGMA busy_timeout;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "wal");
        assert_eq!(timeout, 5000);
    }

    #[test]
    fn persists_and_restores_thinking_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_in_memory().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner =
            SessionRunner::new(ModelRef::new("anthropic", "claude-sonnet-4-0"), policy);
        runner
            .history
            .push(crate::provider::Message::user("hi", vec![]));
        runner.history.push(crate::provider::Message {
            role: crate::provider::Role::Assistant,
            text: "ok".into(),
            context_paths: vec![],
            proposals: vec![],
            decisions: vec![],
            model_ref: Some("anthropic:claude-sonnet-4-0".into()),
            tool_calls: vec![],
            tool_call_id: None,
            tool_name: None,
            thinking_blocks: vec![
                serde_json::json!({"type":"thinking","thinking":"x","signature":"s"}),
            ],
        });
        let meta = store.save_session(&runner, None).unwrap();
        let restored = store
            .restore_by_id(dir.path(), meta.session_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            restored.runner.history.messages()[1].thinking_blocks.len(),
            1
        );
    }

    #[test]
    fn project_id_for_root_returns_none_before_first_save_and_some_after() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_in_memory().unwrap();
        assert_eq!(store.project_id_for_root(dir.path()).unwrap(), None);

        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        runner.history.push_user("halo", vec![]);
        let meta = store.save_session(&runner, None).unwrap();
        assert_eq!(
            store.project_id_for_root(dir.path()).unwrap(),
            Some(meta.project_id)
        );
    }

    #[test]
    fn delete_session_archives_usage_even_before_usage_meter_init() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_in_memory().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        runner.history.push_user("sesi dengan usage", vec![]);
        let meta = store.save_session(&runner, None).unwrap();

        // Simulate legacy DB that has 002_usage applied but NOT 003_usage_preserve yet.
        let mig_002 = include_str!("../../migrations/002_usage.sql");
        store.apply_migration("002_usage", mig_002).unwrap();
        store
            .conn()
            .execute(
                "INSERT INTO usage_event (session_id, request_ref, model_ref, input_tokens, output_tokens, estimated_micro_usd)
                 VALUES (?1, 'req-legacy-1', 'openai:gpt-4o-mini', 1000, 500, 450)",
                params![meta.session_id],
            )
            .unwrap();

        // Deleting session BEFORE UsageMeter::new must archive usage instead of cascading it away.
        assert!(store.delete_session(dir.path(), meta.session_id).unwrap());

        let (archived_micro, archived_events, archived_in, archived_out): (i64, i64, i64, i64) =
            store
                .conn()
                .query_row(
                    "SELECT archived_known_micro_usd, archived_events, archived_input_tokens, archived_output_tokens
                     FROM project_archived_usage WHERE project_id = ?1",
                    params![meta.project_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .unwrap();
        assert_eq!(archived_micro, 450);
        assert_eq!(archived_events, 1);
        assert_eq!(archived_in, 1000);
        assert_eq!(archived_out, 500);
    }

    #[test]
    fn incremental_save_preserves_existing_message_ids_and_persists_active_effort() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_in_memory().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        runner.active_effort = Some(ReasoningEffort::High);
        runner.history.push_user("Turn 1", vec![]);
        runner
            .history
            .push_assistant("Reply 1", vec![], "openai:gpt-4o-mini");

        let meta = store.save_session(&runner, None).unwrap();
        let ids_before: Vec<i64> = {
            let mut stmt = store
                .conn()
                .prepare("SELECT id FROM message WHERE session_id = ?1 ORDER BY id ASC")
                .unwrap();
            stmt.query_map(params![meta.session_id], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        assert_eq!(ids_before.len(), 2);

        // Append a new turn; existing message row IDs must stay unchanged (no delete+reinsert).
        runner.history.push_user("Turn 2", vec![]);
        store.save_session(&runner, Some(meta.session_id)).unwrap();
        let ids_after: Vec<i64> = {
            let mut stmt = store
                .conn()
                .prepare("SELECT id FROM message WHERE session_id = ?1 ORDER BY id ASC")
                .unwrap();
            stmt.query_map(params![meta.session_id], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        assert_eq!(ids_after.len(), 3);
        assert_eq!(&ids_after[..2], &ids_before[..]);

        let restored = store
            .restore_by_id(dir.path(), meta.session_id)
            .unwrap()
            .unwrap();
        assert_eq!(restored.runner.active_effort, Some(ReasoningEffort::High));
        assert_eq!(restored.runner.history.len(), 3);

        // Compaction rewrites history; save_session must fall back to replace cleanly.
        assert!(runner.compact_history(1) > 0);
        store.save_session(&runner, Some(meta.session_id)).unwrap();
        let restored_compact = store
            .restore_by_id(dir.path(), meta.session_id)
            .unwrap()
            .unwrap();
        assert_eq!(restored_compact.runner.history.len(), runner.history.len());
    }

    #[test]
    fn session_bundle_round_trips_as_new_session_and_revalidates_grants() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("catatan.txt"), "isi").unwrap();
        let mut store = SessionStore::open_in_memory().unwrap();
        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        runner.active_effort = Some(ReasoningEffort::Medium);
        runner.policy.grant_file(Path::new("catatan.txt")).unwrap();
        runner.history.push_user("Halo dari ekspor", vec![]);
        runner
            .history
            .push_assistant("Balasan tersimpan", vec![], "openai:gpt-4o-mini");
        let meta = store.save_session(&runner, None).unwrap();

        let bundle = store
            .export_session_bundle(dir.path(), Some(meta.session_id))
            .unwrap();
        assert_eq!(bundle.schema, SESSION_BUNDLE_SCHEMA);
        assert_eq!(bundle.messages.len(), 2);
        assert_eq!(bundle.model_ref, "openai:gpt-4o-mini");
        assert_eq!(bundle.active_effort.as_deref(), Some("medium"));
        assert_eq!(bundle.granted_paths, vec!["catatan.txt".to_string()]);

        // Round-trip through JSON to prove the bundle is truly portable.
        let json = serde_json::to_string(&bundle).unwrap();
        let parsed: SessionBundle = serde_json::from_str(&json).unwrap();

        // Import into a fresh store/root: must create a brand new session.
        let dir2 = tempfile::tempdir().unwrap();
        std::fs::write(dir2.path().join("catatan.txt"), "isi").unwrap();
        std::fs::write(dir2.path().join("rahasia.pem"), "kunci").unwrap();
        let mut store2 = SessionStore::open_in_memory().unwrap();
        let mut tampered = parsed.clone();
        tampered.granted_paths.push("rahasia.pem".to_string()); // sensitive path must be dropped on import
        tampered.granted_paths.push("../luar.txt".to_string());
        let imported = store2
            .import_session_bundle(dir2.path(), &tampered)
            .unwrap();
        let restored = store2
            .restore_by_id(dir2.path(), imported.session_id)
            .unwrap()
            .unwrap();
        assert_eq!(restored.runner.history.len(), 2);
        assert_eq!(restored.runner.active_effort, Some(ReasoningEffort::Medium));
        assert!(restored.runner.policy.is_granted("catatan.txt"));
        assert!(!restored.runner.policy.is_granted("rahasia.pem"));
        assert_eq!(restored.runner.active_model.provider, "openai");

        // Importing again never overwrites the first imported session.
        let second = store2.import_session_bundle(dir2.path(), &parsed).unwrap();
        assert_ne!(second.session_id, imported.session_id);
        assert_eq!(store2.list_sessions(dir2.path()).unwrap().len(), 2);
    }

    #[test]
    fn session_bundle_rejects_unsupported_schema_and_missing_export() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_in_memory().unwrap();
        // No session saved yet -> export fails with NotFound.
        let err = store.export_session_bundle(dir.path(), None).unwrap_err();
        assert!(matches!(err, StoreError::Io(ref e) if e.kind() == std::io::ErrorKind::NotFound));

        let policy = ContextPolicy::new(dir.path()).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        runner.history.push_user("satu", vec![]);
        let meta = store.save_session(&runner, None).unwrap();
        let mut bundle = store
            .export_session_bundle(dir.path(), Some(meta.session_id))
            .unwrap();
        bundle.schema = "dalang.session.bundle.v999".to_string();
        let err = store
            .import_session_bundle(dir.path(), &bundle)
            .unwrap_err();
        assert!(
            matches!(err, StoreError::Io(ref e) if e.kind() == std::io::ErrorKind::InvalidData)
        );

        // Unknown explicit session id is rejected.
        let err = store
            .export_session_bundle(dir.path(), Some(meta.session_id + 999))
            .unwrap_err();
        assert!(matches!(err, StoreError::Io(ref e) if e.kind() == std::io::ErrorKind::NotFound));
    }
}
