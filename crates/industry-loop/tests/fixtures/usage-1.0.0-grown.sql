-- usage.db as industry v1.0.0 leaves a file of version 1 that an older
-- release made: its Store::open moved it up to 4. With the user_version added.
-- Written by `cargo xtask store-dumps`: v1.0.0's code, then sqlite3's .dump.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE IF NOT EXISTS "totals_1" (
               span TEXT NOT NULL, at TEXT NOT NULL, factory TEXT NOT NULL,
               pool TEXT NOT NULL, model TEXT NOT NULL,
               requests INTEGER NOT NULL, unknown INTEGER NOT NULL,
               input INTEGER NOT NULL, output INTEGER NOT NULL, cached INTEGER NOT NULL,
               PRIMARY KEY (span, at, factory, pool, model));
INSERT INTO totals_1 VALUES('day','2026-11-01','acme-web','main','m',3,1,40,5,2);
CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT INTO kv VALUES('offset','0');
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
INSERT INTO totals_2 VALUES('day','2026-11-01','acme-web','-','-','main','m',3,1,40,5,2,0,0);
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
INSERT INTO totals_3 VALUES('day','2026-11-01','acme-web','-','-','main','m',3,1,40,5,2,0,0);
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
INSERT INTO totals VALUES('day','2026-11-01','acme-web','-','-','main','m',3,1,40,5,2,0,0);
COMMIT;
PRAGMA user_version=4;
