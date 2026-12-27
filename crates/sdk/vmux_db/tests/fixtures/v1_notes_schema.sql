CREATE TABLE _schema_checksums (
    version INTEGER PRIMARY KEY,
    digest TEXT NOT NULL
);

CREATE TABLE notes (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    body TEXT NOT NULL
);

CREATE VIRTUAL TABLE notes_fts USING fts5(
    title,
    body,
    content='notes',
    content_rowid='id'
);

CREATE TRIGGER notes_ai AFTER INSERT ON notes BEGIN
    INSERT INTO notes_fts(rowid, title, body)
    VALUES (new.id, new.title, new.body);
END;

CREATE TRIGGER notes_ad AFTER DELETE ON notes BEGIN
    INSERT INTO notes_fts(notes_fts, rowid, title, body)
    VALUES ('delete', old.id, old.title, old.body);
END;

CREATE TRIGGER notes_au AFTER UPDATE ON notes BEGIN
    INSERT INTO notes_fts(notes_fts, rowid, title, body)
    VALUES ('delete', old.id, old.title, old.body);
    INSERT INTO notes_fts(rowid, title, body)
    VALUES (new.id, new.title, new.body);
END;

INSERT INTO notes (id, title, body) VALUES
    (1, 'Bevy ECS Persistence', 'Pure data oriented ECS stores canonical entities in SQLite WAL'),
    (2, 'Migration Safety', 'Transactional schema upgrades preserve existing user rows atomically'),
    (3, 'Unicode Fixture', 'Café résumé 日本語 🚀 handles UTF-8 cleanly');
