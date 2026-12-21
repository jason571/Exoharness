-- Index terminal rows only. Do not persist prompts or response text again.
CREATE INDEX IF NOT EXISTS idx_execution_finished_cursor
    ON execution_runs(finished_at,id) WHERE finished_at IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_execution_session_owner
    ON execution_sessions(owner_user_id,id);
DO $migration$
BEGIN
    IF EXISTS (SELECT FROM pg_extension WHERE extname='vector' AND extnamespace='public'::regnamespace) THEN
        CREATE TABLE IF NOT EXISTS experience_embeddings (
            package_key text NOT NULL,
            resource_key text NOT NULL,
            embedding public.vector(1024) NOT NULL,
            PRIMARY KEY(package_key, resource_key)
        );
    END IF;
END $migration$;
INSERT INTO execution_migrations(version,applied_at)
VALUES(13,(extract(epoch FROM clock_timestamp())*1000)::bigint) ON CONFLICT DO NOTHING;
