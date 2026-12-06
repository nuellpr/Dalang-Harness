-- Preserves cumulative project usage metrics when individual sessions are deleted or pruned.
CREATE TABLE IF NOT EXISTS project_archived_usage (
    project_id INTEGER PRIMARY KEY REFERENCES project(id) ON DELETE CASCADE,
    archived_known_micro_usd INTEGER NOT NULL DEFAULT 0,
    archived_events INTEGER NOT NULL DEFAULT 0,
    archived_unknown_events INTEGER NOT NULL DEFAULT 0,
    archived_input_tokens INTEGER NOT NULL DEFAULT 0,
    archived_output_tokens INTEGER NOT NULL DEFAULT 0
);
