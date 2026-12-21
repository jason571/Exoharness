-- A copied database deliberately retains its identity until deliberately reprovisioned.
CREATE TABLE IF NOT EXISTS evaluation_namespace (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    identity uuid NOT NULL DEFAULT gen_random_uuid()
);
INSERT INTO evaluation_namespace DEFAULT VALUES ON CONFLICT DO NOTHING;
