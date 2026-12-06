-- Fase 3: Proyek, sesi, izin baca file per proyek, dan riwayat pesan netral.
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS project (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    root TEXT NOT NULL UNIQUE,
    model_ref TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS session (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES project(id) ON DELETE CASCADE,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_session_project_updated
    ON session (project_id, updated_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS file_grant (
    project_id INTEGER NOT NULL REFERENCES project(id) ON DELETE CASCADE,
    relative_path TEXT NOT NULL,
    PRIMARY KEY (project_id, relative_path)
);

CREATE TABLE IF NOT EXISTS message (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES session(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    content_json TEXT NOT NULL,
    model_ref TEXT NULL
);

CREATE INDEX IF NOT EXISTS idx_message_session_order
    ON message (session_id, id ASC);
