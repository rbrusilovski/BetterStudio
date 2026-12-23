-- knowledge.db, format 1. Rebuilt whole by every fetch, never changed in place, so any change here
-- is a new format (store.rs, FORMAT). application_id is 0x42534B4E ("BSKN").
CREATE TABLE info (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE source (id TEXT PRIMARY KEY, repository TEXT NOT NULL, commit_id TEXT NOT NULL,
  commit_date TEXT NOT NULL) STRICT, WITHOUT ROWID;
-- words: whose they are, 'roblox', 'community' or 'ours'. leads: JSON list.
CREATE TABLE record (id TEXT PRIMARY KEY, source TEXT NOT NULL REFERENCES source(id),
  path TEXT NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('page', 'engine', 'code')),
  words TEXT NOT NULL CHECK (words IN ('roblox', 'community', 'ours')), title TEXT NOT NULL,
  link TEXT NOT NULL, front_matter TEXT, text TEXT NOT NULL, same_text_as TEXT, leads TEXT NOT NULL,
  passages_left_out INTEGER NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE credit (record TEXT NOT NULL REFERENCES record(id), row TEXT NOT NULL,
  covers TEXT NOT NULL, license TEXT NOT NULL, line TEXT NOT NULL,
  PRIMARY KEY (record, row)) STRICT, WITHOUT ROWID;
-- Decision 0016 row 3a: names and written text. parameter_text and return_text: JSON lists.
CREATE TABLE symbol (id TEXT PRIMARY KEY, record TEXT NOT NULL REFERENCES record(id),
  position INTEGER NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL, summary TEXT, description TEXT,
  deprecation_message TEXT, parameter_text TEXT NOT NULL, return_text TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE INDEX symbol_name ON symbol(name);
-- Decision 0016 row 3b, and nothing else: every other field, as JSON. remove-engine-data empties it.
CREATE TABLE engine_data (symbol TEXT NOT NULL REFERENCES symbol(id), field TEXT NOT NULL,
  value TEXT NOT NULL, PRIMARY KEY (symbol, field)) STRICT, WITHOUT ROWID;
