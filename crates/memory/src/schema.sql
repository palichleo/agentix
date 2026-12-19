CREATE TABLE IF NOT EXISTS sessions (
  id TEXT PRIMARY KEY, created_at INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS events (
  sequence INTEGER PRIMARY KEY,
  session TEXT NOT NULL REFERENCES sessions(id),
  task TEXT NOT NULL, at INTEGER NOT NULL, type TEXT NOT NULL,
  payload TEXT NOT NULL CHECK(json_valid(payload))
) STRICT;
CREATE INDEX IF NOT EXISTS event_session ON events(session, sequence);
CREATE TABLE IF NOT EXISTS memories (
  rowid INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  session TEXT NOT NULL REFERENCES sessions(id),
  content TEXT NOT NULL,
  category TEXT NOT NULL CHECK(category IN ('working','episodic','semantic','procedural','prospective')),
  source TEXT NOT NULL CHECK(source IN ('user','assistant')),
  verified INTEGER NOT NULL CHECK(verified IN (0,1) AND (source='user' OR verified=0)),
  created_at INTEGER NOT NULL, valid_until INTEGER,
  topic TEXT, supersedes TEXT REFERENCES memories(id) ON DELETE SET NULL,
  CHECK(valid_until IS NULL OR valid_until >= created_at)
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS active_topic ON memories(session, topic)
  WHERE valid_until IS NULL AND topic IS NOT NULL;
CREATE INDEX IF NOT EXISTS timeline ON memories(session, created_at DESC);
CREATE TABLE IF NOT EXISTS sources (
  derived TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
  original TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
  PRIMARY KEY(original, derived)
) STRICT;
DROP TRIGGER IF EXISTS index_memory;
DROP TRIGGER IF EXISTS unindex_memory;
DROP TABLE IF EXISTS recall;
CREATE VIRTUAL TABLE recall USING fts5(
  content, topic, content='memories', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER IF NOT EXISTS index_memory AFTER INSERT ON memories BEGIN
  INSERT INTO recall(rowid, content, topic) VALUES(new.rowid, new.content, new.topic);
END;
CREATE TRIGGER IF NOT EXISTS unindex_memory AFTER DELETE ON memories BEGIN
  INSERT INTO recall(recall, rowid, content, topic) VALUES('delete', old.rowid, old.content, old.topic);
END;
INSERT INTO recall(recall) VALUES('rebuild');
PRAGMA user_version=2;
