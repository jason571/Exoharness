-- The administrative default is implicit. Only additional grants need rows.
CREATE TABLE auth_user_assistant_choices (
    user_id TEXT NOT NULL REFERENCES auth_users(id) ON DELETE CASCADE,
    assistant_id TEXT NOT NULL,
    selected BIGINT NOT NULL DEFAULT 0 CHECK (selected IN (0, 1)),
    PRIMARY KEY (user_id, assistant_id)
);
CREATE UNIQUE INDEX auth_one_selected_assistant ON auth_user_assistant_choices(user_id) WHERE selected=1;
CREATE INDEX auth_assistant_choices_references ON auth_user_assistant_choices(assistant_id);
