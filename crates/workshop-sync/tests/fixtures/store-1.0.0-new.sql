-- The workshop's store as industry v1.0.0 leaves one it made: a chat line, a
-- person's chat about a ticket with a shaped answer, and a ticket's state
-- with its history.
-- Written by `cargo xtask store-dumps`: v1.0.0's code, then sqlite3's .dump.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE lines (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    line TEXT NOT NULL
);
INSERT INTO lines VALUES(1,'alpha','{"kind":"admin","text":"kept","links":[],"at":5}');
CREATE TABLE kv (
    factory TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (factory, key)
);
CREATE TABLE shifts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    started INTEGER NOT NULL,
    ended INTEGER,
    why TEXT,
    minutes INTEGER,
    peak INTEGER,
    skills TEXT
);
CREATE TABLE shift_skill_repos (
    shift INTEGER NOT NULL REFERENCES shifts (id),
    repo TEXT NOT NULL,
    commit_id TEXT NOT NULL,
    PRIMARY KEY (shift, repo)
);
CREATE TABLE skill_reads (
    shift INTEGER NOT NULL REFERENCES shifts (id),
    path TEXT NOT NULL,
    count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (shift, path)
);
CREATE TABLE tickets (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    state TEXT NOT NULL,
    seen INTEGER,
    updated INTEGER NOT NULL,
    PRIMARY KEY (factory, issue)
);
INSERT INTO tickets VALUES('alpha',2,'"Queued"',10,11);
CREATE TABLE ticket_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    at INTEGER NOT NULL,
    before TEXT NOT NULL,
    after TEXT NOT NULL,
    source TEXT NOT NULL,
    what TEXT NOT NULL
);
INSERT INTO ticket_history VALUES(1,'alpha',2,10,'Not assigned','Assigned to be worked on','{"Person":"acme-owner"}','set');
CREATE TABLE ticket_chat (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    login TEXT NOT NULL,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    logged TEXT,
    shaped INTEGER NOT NULL DEFAULT 0
);
INSERT INTO ticket_chat VALUES(1,'alpha',7,'ann',10,'say','why is it stuck?',NULL,0);
INSERT INTO ticket_chat VALUES(2,'alpha',7,'ann',11,'assistant','It waits on a review.',NULL,1);
CREATE TABLE answers (
    factory TEXT NOT NULL,
    id INTEGER NOT NULL,
    answer TEXT NOT NULL,
    PRIMARY KEY (factory, id)
);
CREATE TABLE guard_holds (
    factory TEXT NOT NULL,
    day TEXT NOT NULL,
    count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (factory, day)
);
CREATE TABLE pending (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    kind TEXT NOT NULL,
    choice TEXT,
    by TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (factory, issue)
);
CREATE TABLE holds (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    by TEXT NOT NULL,
    reason TEXT NOT NULL,
    waited_on TEXT NOT NULL,
    PRIMARY KEY (factory, issue)
);
DELETE FROM sqlite_sequence;
INSERT INTO sqlite_sequence VALUES('lines',1);
INSERT INTO sqlite_sequence VALUES('ticket_chat',2);
INSERT INTO sqlite_sequence VALUES('ticket_history',1);
CREATE INDEX lines_factory ON lines (factory, seq);
CREATE UNIQUE INDEX ticket_history_once
    ON ticket_history (factory, issue, at, source, what);
CREATE INDEX ticket_chat_of ON ticket_chat (factory, issue, login, id);
COMMIT;
