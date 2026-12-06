-- Fase 4: Konfigurasi anggaran per proyek dan pencatatan pemakaian unik per permintaan.
ALTER TABLE project ADD COLUMN budget_micro_usd INTEGER NULL;
ALTER TABLE project ADD COLUMN warn_pct INTEGER NULL;

CREATE TABLE IF NOT EXISTS usage_event (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES session(id) ON DELETE CASCADE,
    request_ref TEXT NOT NULL UNIQUE,
    model_ref TEXT NOT NULL,
    input_tokens INTEGER NULL,
    output_tokens INTEGER NULL,
    estimated_micro_usd INTEGER NULL
);

CREATE INDEX IF NOT EXISTS idx_usage_event_session
    ON usage_event (session_id);
