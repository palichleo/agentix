-- Additive extension to v2. Earlier desktops can still open the shared journal.
CREATE TABLE IF NOT EXISTS workshop_runs (
    task TEXT PRIMARY KEY,
    session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    started INTEGER NOT NULL,
    prompt TEXT,
    question TEXT REFERENCES memories(id) ON DELETE CASCADE,
    answer TEXT REFERENCES memories(id) ON DELETE CASCADE,
    CHECK ((answer IS NULL) = (question IS NULL) AND (answer IS NULL) != (prompt IS NULL))
) STRICT;
CREATE INDEX IF NOT EXISTS workshop_session ON workshop_runs(session, started);
CREATE INDEX IF NOT EXISTS workshop_answer ON workshop_runs(answer);
CREATE INDEX IF NOT EXISTS workshop_question ON workshop_runs(question);
CREATE TABLE IF NOT EXISTS workshop_steps (
    task TEXT NOT NULL REFERENCES workshop_runs(task) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    payload TEXT NOT NULL CHECK(json_valid(payload)),
    PRIMARY KEY(task, position)
) STRICT;
