-- .betterstudio/evidence.db, format 1 (decision 0012 rule 8). The store sets user_version 1 and
-- application_id 0x42534556 ("BSEV") in the same transaction. An existing file must hold exactly
-- this schema, as sqlite_schema records it, so any change here is a new format.
CREATE TABLE project (id TEXT NOT NULL) STRICT;
CREATE TABLE evidence (seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE,
  result TEXT NOT NULL, record TEXT NOT NULL) STRICT;
CREATE TABLE tested (evidence INTEGER NOT NULL REFERENCES evidence(seq), kind TEXT NOT NULL,
  resource TEXT NOT NULL, studio_id TEXT, path TEXT) STRICT;
CREATE INDEX tested_resource ON tested(kind, resource);
CREATE INDEX tested_path ON tested(studio_id, path);
CREATE TABLE stale (evidence INTEGER PRIMARY KEY REFERENCES evidence(seq), mark TEXT NOT NULL) STRICT;
CREATE TABLE running (id INTEGER PRIMARY KEY AUTOINCREMENT, daemon_run TEXT NOT NULL, note TEXT NOT NULL) STRICT;
CREATE TRIGGER project_no_update BEFORE UPDATE ON project
  BEGIN SELECT RAISE(ABORT, 'evidence is append-only'); END;
CREATE TRIGGER project_no_delete BEFORE DELETE ON project
  BEGIN SELECT RAISE(ABORT, 'evidence is append-only'); END;
CREATE TRIGGER evidence_no_update BEFORE UPDATE ON evidence
  BEGIN SELECT RAISE(ABORT, 'evidence is append-only'); END;
CREATE TRIGGER evidence_no_delete BEFORE DELETE ON evidence
  BEGIN SELECT RAISE(ABORT, 'evidence is append-only'); END;
CREATE TRIGGER tested_no_update BEFORE UPDATE ON tested
  BEGIN SELECT RAISE(ABORT, 'evidence is append-only'); END;
CREATE TRIGGER tested_no_delete BEFORE DELETE ON tested
  BEGIN SELECT RAISE(ABORT, 'evidence is append-only'); END;
CREATE TRIGGER stale_no_update BEFORE UPDATE ON stale
  BEGIN SELECT RAISE(ABORT, 'evidence is append-only'); END;
CREATE TRIGGER stale_no_delete BEFORE DELETE ON stale
  BEGIN SELECT RAISE(ABORT, 'evidence is append-only'); END;
