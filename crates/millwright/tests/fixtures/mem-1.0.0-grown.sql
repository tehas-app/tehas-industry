-- The millwright's memory as industry v1.0.0 leaves the oldest one, with a
-- row in each table, after its `industry-millwright mem init` brought it up
-- to date. Made by running the v1.0.0 tag's code on that memory, then
-- sqlite3's .dump. The added columns sit last, where ALTER TABLE put them.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE cases (id INTEGER PRIMARY KEY, at TEXT NOT NULL, industry TEXT NOT NULL,
  factory TEXT NOT NULL, issue INTEGER NOT NULL, signal TEXT NOT NULL, cause TEXT NOT NULL,
  action TEXT NOT NULL, evidence TEXT NOT NULL DEFAULT '', outcome TEXT NOT NULL DEFAULT 'pending',
  outcome_at TEXT, pr INTEGER, note TEXT NOT NULL DEFAULT '', skills TEXT NOT NULL DEFAULT '', traits TEXT NOT NULL DEFAULT '');
INSERT INTO cases VALUES(1,'t','i1','f1',7,'cap-o','c','a','','pending',NULL,NULL,'','','');
CREATE TABLE lesson_cases (lesson INTEGER NOT NULL REFERENCES lessons (id),
  case_id INTEGER NOT NULL REFERENCES cases (id), PRIMARY KEY (lesson, case_id));
INSERT INTO lesson_cases VALUES(1,1);
CREATE TABLE actions (at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
  issue INTEGER NOT NULL, verb TEXT NOT NULL, detail TEXT NOT NULL, skills TEXT NOT NULL DEFAULT '');
INSERT INTO actions VALUES('t','i1','f1',7,'label','x','');
CREATE TABLE observations (at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
  key TEXT NOT NULL, value TEXT NOT NULL);
INSERT INTO observations VALUES('t','i1','f1','eras','v');
CREATE TABLE asks (id INTEGER PRIMARY KEY, at TEXT NOT NULL, industry TEXT NOT NULL,
  factory TEXT NOT NULL, issue INTEGER NOT NULL, question TEXT NOT NULL, answer TEXT,
  answered_at TEXT, options TEXT NOT NULL DEFAULT '', pr INTEGER, restated_at TEXT);
INSERT INTO asks VALUES(1,'t','i1','f1',7,'q?',NULL,NULL,'',NULL,NULL);
CREATE TABLE holds (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  industry TEXT NOT NULL,
  factory TEXT NOT NULL,
  scope TEXT NOT NULL CHECK (scope IN ('all', 'factory', 'issues')),
  target TEXT CHECK ((scope = 'all') = (target IS NULL)),
  issues TEXT CHECK ((scope = 'issues') = (issues IS NOT NULL)),
  who TEXT NOT NULL CHECK (who != ''),
  lifts_when TEXT NOT NULL CHECK (lifts_when != ''),
  text TEXT NOT NULL,
  lifted_at TEXT,
  lifted_by TEXT
);
CREATE TABLE triage (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  industry TEXT NOT NULL,
  factory TEXT NOT NULL,
  item INTEGER NOT NULL,
  verdict TEXT NOT NULL CHECK (verdict IN ('fixed','moot','duplicate','batch','factory','by-hand','other-team','split','owner','security')),
  source TEXT NOT NULL CHECK (source IN ('millwright', 'loop', 'other')),
  filed_at TEXT NOT NULL,
  planned TEXT NOT NULL,
  security INTEGER NOT NULL DEFAULT 0,
  ticket TEXT,
  applied_at TEXT,
  outcome TEXT CHECK (outcome IN ('shipped', 'dropped', 'merged')),
  outcome_at TEXT,
  note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS "lessons" (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  scope TEXT NOT NULL CHECK (scope IN ('global', 'industry', 'factory', 'trait')),
  industry TEXT,
  factory TEXT,
  topic TEXT NOT NULL,
  rule TEXT NOT NULL,
  why TEXT NOT NULL,
  seen INTEGER NOT NULL DEFAULT 1,
  last_seen TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'candidate'
    CHECK (status IN ('candidate', 'adopted', 'retired')),
  trait TEXT CHECK ((scope = 'trait') = (trait IS NOT NULL)),
  reviewed_at TEXT,
  setting TEXT,
  source TEXT,
  retired_at TEXT,
  retired_by TEXT
);
INSERT INTO lessons VALUES(1,'t','factory','i1','f1','topic-o','rule o','why o',3,'t','candidate',NULL,NULL,NULL,NULL,NULL,NULL);
CREATE TABLE IF NOT EXISTS "audits" (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  industry TEXT NOT NULL,
  factory TEXT NOT NULL,
  target TEXT NOT NULL,
  lens TEXT NOT NULL CHECK (lens IN ('security','error-handling','type-safety','performance','architecture','simplicity','patrol')),
  rev TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'done', 'abandoned')),
  ended_at TEXT,
  findings TEXT NOT NULL DEFAULT ''
);
INSERT INTO audits VALUES(1,'t','i1','f1','web','security','abc','running',NULL,'');
CREATE INDEX cases_signal ON cases (signal);
CREATE INDEX cases_issue ON cases (industry, factory, issue);
COMMIT;
