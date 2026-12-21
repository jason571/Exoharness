-- Derived, session-local excerpts. The journal remains authoritative.
CREATE TABLE IF NOT EXISTS history_excerpts (
    turn_id text PRIMARY KEY REFERENCES execution_turns(id) ON DELETE CASCADE,
    session_id text NOT NULL REFERENCES execution_sessions(id) ON DELETE CASCADE,
    ordinal bigint NOT NULL,
    excerpt text NOT NULL,
    terms text[] NOT NULL,
    standing boolean NOT NULL,
    UNIQUE(session_id,ordinal)
);
CREATE INDEX IF NOT EXISTS history_standing ON history_excerpts(session_id,ordinal DESC) WHERE standing;
CREATE INDEX IF NOT EXISTS history_terms ON history_excerpts USING gin(terms);
CREATE TABLE IF NOT EXISTS history_index_progress (
    session_id text PRIMARY KEY REFERENCES execution_sessions(id) ON DELETE CASCADE,
    revision text NOT NULL,
    through_ordinal bigint NOT NULL
);
-- Recheck on startup so an operator can enable pgvector after migration.
DO $migration$
BEGIN
    IF EXISTS (SELECT FROM pg_extension WHERE extname='vector' AND extnamespace='public'::regnamespace) THEN
        CREATE TABLE IF NOT EXISTS history_embeddings (
            turn_id text PRIMARY KEY REFERENCES history_excerpts(turn_id) ON DELETE CASCADE,
            revision text NOT NULL,
            embedding public.vector(1024) NOT NULL
        );
    END IF;
END $migration$;
INSERT INTO execution_migrations(version,applied_at)
VALUES (11,(EXTRACT(EPOCH FROM clock_timestamp())*1000)::bigint)
ON CONFLICT DO NOTHING;
