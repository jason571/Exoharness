-- Default conversations and message receipts are separate from browser chat.
CREATE TABLE IF NOT EXISTS execution_external_chat_defaults (
    client_id TEXT NOT NULL,
    owner_user_id TEXT NOT NULL,
    session_id TEXT NOT NULL UNIQUE REFERENCES execution_external_sessions(session_id),
    PRIMARY KEY (client_id, owner_user_id)
);
CREATE TABLE IF NOT EXISTS execution_external_chat_requests (
    client_id TEXT NOT NULL,
    owner_user_id TEXT NOT NULL,
    request_key_digest TEXT NOT NULL,
    request_digest TEXT NOT NULL,
    session_id TEXT NOT NULL REFERENCES execution_external_sessions(session_id),
    run_id TEXT NOT NULL UNIQUE REFERENCES execution_runs(id),
    PRIMARY KEY (client_id, owner_user_id, request_key_digest)
);
