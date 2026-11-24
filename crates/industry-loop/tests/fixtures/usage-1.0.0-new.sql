-- usage.db as industry v1.0.0 leaves a file it made: its Store::open, then one
-- record read with catch_up, with the user_version added. The emptied tables
-- totals_1 to totals_3 are what its road through the versions left behind.
-- Written by `cargo xtask store-dumps`: v1.0.0's code, then sqlite3's .dump.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE IF NOT EXISTS "totals_1" (
      span TEXT NOT NULL,
      at TEXT NOT NULL,
      factory TEXT NOT NULL,
      pool TEXT NOT NULL,
      model TEXT NOT NULL,
      requests INTEGER NOT NULL,
      unknown INTEGER NOT NULL,
      input INTEGER NOT NULL,
      output INTEGER NOT NULL,
      cached INTEGER NOT NULL,
      PRIMARY KEY (span, at, factory, pool, model)
    );
CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT INTO kv VALUES('unreadable','0');
INSERT INTO kv VALUES('offset','146');
INSERT INTO kv VALUES('head','7b2274696d65223a22323032362d31312d30315431323a30303a30375a222c2263616c6c6572223a2261636d652d776562222c22706f6f6c223a226d61696e22');
CREATE TABLE IF NOT EXISTS "totals_2" (
      span TEXT NOT NULL,
      at TEXT NOT NULL,
      factory TEXT NOT NULL,
      person TEXT NOT NULL DEFAULT '-',
      issue TEXT NOT NULL DEFAULT '-',
      pool TEXT NOT NULL,
      model TEXT NOT NULL,
      requests INTEGER NOT NULL,
      unknown INTEGER NOT NULL,
      input INTEGER NOT NULL,
      output INTEGER NOT NULL,
      cached INTEGER NOT NULL,
      timed INTEGER NOT NULL DEFAULT 0,
      rate_sum INTEGER NOT NULL DEFAULT 0,
      PRIMARY KEY (span, at, factory, person, issue, pool, model)
    );
CREATE TABLE IF NOT EXISTS "totals_3" (
      span TEXT NOT NULL,
      at TEXT NOT NULL,
      factory TEXT NOT NULL,
      person TEXT NOT NULL DEFAULT '-',
      issue TEXT NOT NULL DEFAULT '-',
      pool TEXT NOT NULL,
      model TEXT NOT NULL,
      requests INTEGER NOT NULL,
      unknown INTEGER NOT NULL,
      input INTEGER NOT NULL,
      output INTEGER NOT NULL,
      cached INTEGER NOT NULL,
      timed INTEGER NOT NULL DEFAULT 0,
      rate_sum INTEGER NOT NULL DEFAULT 0,
      PRIMARY KEY (span, at, factory, person, issue, pool, model)
    );
CREATE TABLE totals (
      span TEXT NOT NULL,
      at TEXT NOT NULL,
      factory TEXT NOT NULL,
      person TEXT NOT NULL DEFAULT '-',
      issue TEXT NOT NULL DEFAULT '-',
      pool TEXT NOT NULL,
      model TEXT NOT NULL,
      requests INTEGER NOT NULL,
      unknown INTEGER NOT NULL,
      input INTEGER NOT NULL,
      output INTEGER NOT NULL,
      cached INTEGER NOT NULL,
      timed INTEGER NOT NULL DEFAULT 0,
      rate_sum INTEGER NOT NULL DEFAULT 0,
      PRIMARY KEY (span, at, factory, person, issue, pool, model)
    );
INSERT INTO totals VALUES('day','2026-11-01','acme-web','-','-','main','m',1,0,10,1,0,0,0);
INSERT INTO totals VALUES('hour','2026-11-01T12','acme-web','-','-','main','m',1,0,10,1,0,0,0);
INSERT INTO totals VALUES('minute','2026-11-01T12:00','acme-web','-','-','main','m',1,0,10,1,0,0,0);
COMMIT;
PRAGMA user_version=4;
