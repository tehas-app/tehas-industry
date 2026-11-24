-- The wizard's store as industry v1.0.0 leaves one it made: a draft with a
-- person's line, a wizard's line with an offer, and a ticket version a
-- plugin skill shaped. The draft's token, which v1.0.0 draws at random, is
-- set to the one the tests pin.
-- Written by `cargo xtask store-dumps`: v1.0.0's code, then sqlite3's .dump.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE drafts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    login TEXT NOT NULL,
    kind TEXT NOT NULL,
    part TEXT,
    title TEXT,
    body TEXT,
    touched INTEGER NOT NULL,
    kept INTEGER NOT NULL DEFAULT 0,
    filed_number INTEGER,
    filed_url TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    tokens INTEGER NOT NULL DEFAULT 0,
    searched INTEGER NOT NULL DEFAULT 0,
    token TEXT,
    shaped_with TEXT
);
INSERT INTO drafts VALUES(1,'acme','ann','bug','Panel','T','B',103,0,NULL,NULL,2,0,0,'e3e943272f5730045daa739d89fc76c5',NULL);
CREATE TABLE lines (
    draft INTEGER NOT NULL REFERENCES drafts (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    who TEXT NOT NULL,
    text TEXT NOT NULL,
    step INTEGER NOT NULL,
    superseded INTEGER NOT NULL DEFAULT 0,
    choices TEXT,
    issue INTEGER,
    PRIMARY KEY (draft, seq)
) WITHOUT ROWID;
INSERT INTO lines VALUES(1,1,101,'person','the chat jumps',1,0,NULL,NULL);
INSERT INTO lines VALUES(1,2,102,'wizard','Issue 12 is the same.',1,0,'["Yes, that chat"]',12);
INSERT INTO lines VALUES(1,3,103,'card','T',1,0,NULL,NULL);
CREATE TABLE ticket_versions (
    draft INTEGER NOT NULL REFERENCES drafts (id) ON DELETE CASCADE,
    n INTEGER NOT NULL,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    part TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    shaped TEXT,
    shaped_with TEXT,
    PRIMARY KEY (draft, n)
) WITHOUT ROWID;
INSERT INTO ticket_versions VALUES(1,1,103,'bug','Panel','T','B','["specs@0123:grill","specs@0123:spec"]','["Spec interview"]');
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
