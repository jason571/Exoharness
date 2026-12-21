CREATE TABLE IF NOT EXISTS execution_external_runs (
    run_id TEXT PRIMARY KEY REFERENCES execution_runs(id),
    client_id TEXT NOT NULL,
    owner_user_id TEXT NOT NULL,
    assistant_id TEXT NOT NULL,
    key_digest TEXT NOT NULL,
    request_digest TEXT NOT NULL,
    workflow TEXT NOT NULL,
    input_json TEXT NOT NULL,
    progress_json TEXT,
    UNIQUE (client_id, owner_user_id, key_digest)
);
CREATE INDEX IF NOT EXISTS execution_external_runs_account_idx
    ON execution_external_runs (client_id, owner_user_id, assistant_id, run_id);
ALTER TABLE execution_external_runs ADD COLUMN IF NOT EXISTS progress_json TEXT;
