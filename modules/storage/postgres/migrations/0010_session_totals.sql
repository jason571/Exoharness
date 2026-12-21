-- Older writers also pass through these triggers during a rolling upgrade.
-- Session ownership and the session -> run lock order remain unchanged.
DO $migration$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM execution_migrations WHERE version=10) THEN
        ALTER TABLE execution_sessions
            ADD COLUMN turn_total bigint NOT NULL DEFAULT 0,
            ADD COLUMN event_total bigint NOT NULL DEFAULT 0;
        UPDATE execution_sessions s SET turn_total=t.total
          FROM (SELECT session_id,count(*) AS total FROM execution_turns GROUP BY session_id) t
         WHERE s.id=t.session_id;
        UPDATE execution_sessions s SET event_total=r.total
          FROM (SELECT session_id,sum(last_sequence)::bigint AS total FROM execution_runs GROUP BY session_id) r
         WHERE s.id=r.session_id;
        INSERT INTO execution_migrations(version,applied_at)
        VALUES (10,(EXTRACT(EPOCH FROM clock_timestamp())*1000)::bigint);
    END IF;
END $migration$;

CREATE OR REPLACE FUNCTION maintain_session_totals() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $body$
DECLARE
    turns bigint := 0;
    events bigint := 0;
BEGIN
    IF TG_TABLE_NAME='execution_turns' THEN
        turns := CASE WHEN TG_OP='INSERT' THEN 1 ELSE -1 END;
    ELSE
        events := COALESCE(NEW.last_sequence,0)-COALESCE(OLD.last_sequence,0);
    END IF;
    IF turns<>0 OR events<>0 THEN
        UPDATE execution_sessions SET turn_total=turn_total+turns,event_total=event_total+events
        WHERE id=COALESCE(NEW.session_id,OLD.session_id);
    END IF;
    RETURN NULL;
END $body$;
CREATE OR REPLACE TRIGGER count_session_turns AFTER INSERT OR DELETE ON execution_turns
    FOR EACH ROW EXECUTE FUNCTION maintain_session_totals();
CREATE OR REPLACE TRIGGER count_session_events AFTER INSERT OR DELETE OR UPDATE OF last_sequence ON execution_runs
    FOR EACH ROW EXECUTE FUNCTION maintain_session_totals();
CREATE INDEX IF NOT EXISTS idx_session_unfinished_runs ON execution_runs(session_id)
    WHERE status IN ('queued','pending','running','waiting_authorization');
