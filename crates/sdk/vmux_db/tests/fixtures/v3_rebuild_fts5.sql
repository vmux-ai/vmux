DROP TRIGGER notes_ai;
DROP TRIGGER notes_ad;
DROP TRIGGER notes_au;
DROP TABLE notes_fts;

CREATE VIRTUAL TABLE notes_fts USING fts5(
    title,
    body,
    tags,
    summary,
    content='notes',
    content_rowid='id'
);

CREATE TRIGGER notes_ai AFTER INSERT ON notes BEGIN
    INSERT INTO notes_fts(rowid, title, body, tags, summary)
    VALUES (new.id, new.title, new.body, new.tags, new.summary);
END;

CREATE TRIGGER notes_ad AFTER DELETE ON notes BEGIN
    INSERT INTO notes_fts(notes_fts, rowid, title, body, tags, summary)
    VALUES ('delete', old.id, old.title, old.body, old.tags, old.summary);
END;

CREATE TRIGGER notes_au AFTER UPDATE ON notes BEGIN
    INSERT INTO notes_fts(notes_fts, rowid, title, body, tags, summary)
    VALUES ('delete', old.id, old.title, old.body, old.tags, old.summary);
    INSERT INTO notes_fts(rowid, title, body, tags, summary)
    VALUES (new.id, new.title, new.body, new.tags, new.summary);
END;

INSERT INTO notes_fts(notes_fts) VALUES('rebuild');

CREATE INDEX idx_notes_archived ON notes(archived);
