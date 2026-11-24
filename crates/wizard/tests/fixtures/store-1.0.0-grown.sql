-- The wizard's store as industry v1.0.0 leaves the oldest one (drafts with
-- no token and no shaped_with, lines with no choices and no issue, ticket
-- versions with no shaped columns) after its Store::open added the columns
-- and gave the draft its token, set then to the one the tests pin.
-- Written by `cargo xtask store-dumps`: v1.0.0's code, then sqlite3's .dump.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE drafts (
                id INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL,
                login TEXT NOT NULL, kind TEXT NOT NULL, part TEXT, title TEXT, body TEXT,
                touched INTEGER NOT NULL, kept INTEGER NOT NULL DEFAULT 0,
                filed_number INTEGER, filed_url TEXT, version INTEGER NOT NULL DEFAULT 1,
                tokens INTEGER NOT NULL DEFAULT 0, searched INTEGER NOT NULL DEFAULT 0, shaped_with TEXT, token TEXT);
INSERT INTO drafts VALUES(1,'acme','ann','bug',NULL,NULL,NULL,1,0,NULL,NULL,1,0,0,NULL,'60f0ce410771ba71f6024742788c502d');
CREATE TABLE lines (
                draft INTEGER NOT NULL, seq INTEGER NOT NULL, at INTEGER NOT NULL,
                who TEXT NOT NULL, text TEXT NOT NULL, step INTEGER NOT NULL,
                superseded INTEGER NOT NULL DEFAULT 0, choices TEXT, issue INTEGER,
                PRIMARY KEY (draft, seq)) WITHOUT ROWID;
INSERT INTO lines VALUES(1,1,100,'person','the chat jumps',1,0,NULL,NULL);
CREATE TABLE ticket_versions (
                draft INTEGER NOT NULL, n INTEGER NOT NULL, at INTEGER NOT NULL,
                kind TEXT NOT NULL, part TEXT NOT NULL, title TEXT NOT NULL,
                body TEXT NOT NULL, shaped TEXT, shaped_with TEXT, PRIMARY KEY (draft, n)) WITHOUT ROWID;
INSERT INTO ticket_versions VALUES(1,1,100,'bug','P','Old','B',NULL,NULL);
CREATE TABLE uses (
    factory TEXT NOT NULL,
    login TEXT NOT NULL,
    at INTEGER NOT NULL,
    what TEXT NOT NULL,
    amount INTEGER NOT NULL
);
DELETE FROM sqlite_sequence;
INSERT INTO sqlite_sequence VALUES('drafts',1);
CREATE INDEX drafts_owner ON drafts (factory, login);
CREATE INDEX uses_at ON uses (at);
COMMIT;
