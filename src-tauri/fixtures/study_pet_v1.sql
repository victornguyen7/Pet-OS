-- Study Pet's file as its commit 4b044e7 left it, version 1: no tasks yet.
-- Made-up rows, written with the statements of Study Pet's own commits.
PRAGMA foreign_keys = OFF;
BEGIN TRANSACTION;
CREATE TABLE preset (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            focus_min INTEGER NOT NULL,
            break_min INTEGER NOT NULL
        );
INSERT INTO "preset" VALUES(1,'25/5',25,5);
INSERT INTO "preset" VALUES(2,'50/10',50,10);
INSERT INTO "preset" VALUES(3,'40/8',40,8);
CREATE TABLE session (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL,
            ended_at TEXT,
            planned_min INTEGER NOT NULL,
            break_min INTEGER NOT NULL
        , label TEXT);
INSERT INTO "session" VALUES(1,'2026-10-03T16:00:00+00:00','2026-10-03T16:50:00+00:00',50,5,'reading');
INSERT INTO "session" VALUES(2,'2026-10-03T18:00:00+00:00','2026-10-03T18:07:00+00:00',25,5,NULL);
CREATE TABLE setting (key TEXT PRIMARY KEY, value);
INSERT INTO "setting" VALUES('streak_threshold_min',40.0);
COMMIT;
PRAGMA user_version = 1;
PRAGMA foreign_keys = ON;
