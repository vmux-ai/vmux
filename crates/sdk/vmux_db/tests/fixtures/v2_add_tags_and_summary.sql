ALTER TABLE notes ADD COLUMN tags TEXT NOT NULL DEFAULT '';
ALTER TABLE notes ADD COLUMN summary TEXT NOT NULL DEFAULT '';
ALTER TABLE notes ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;

UPDATE notes
SET tags = 'ecs,sqlite,wal', summary = 'Core ECS persistence guide'
WHERE id = 1;

UPDATE notes
SET tags = 'migrations,atomic,safety', summary = 'Transactional upgrade invariants'
WHERE id = 2;

UPDATE notes
SET tags = 'utf8,i18n,unicode', summary = 'Multilingual content check'
WHERE id = 3;

CREATE TABLE note_revisions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    note_id INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    checksum TEXT NOT NULL
);

INSERT INTO note_revisions (note_id, revision, checksum) VALUES
    (1, 1, 'v2-baseline-1'),
    (2, 1, 'v2-baseline-2'),
    (3, 1, 'v2-baseline-3');
