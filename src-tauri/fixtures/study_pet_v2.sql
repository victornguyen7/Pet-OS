-- Study Pet's file as its commit e1dcfdf left it, version 2: typed tasks, no feeds and nothing recorded.
-- Made-up rows, written with the statements of Study Pet's own commits.
PRAGMA foreign_keys = OFF;
BEGIN TRANSACTION;
CREATE TABLE calendar_event (
            id INTEGER PRIMARY KEY,
            source TEXT NOT NULL,
            uid TEXT NOT NULL,
            title TEXT NOT NULL,
            start_at TEXT NOT NULL, -- UTC timestamp, or YYYY-MM-DD when all_day
            end_at TEXT NOT NULL,
            all_day INTEGER NOT NULL DEFAULT 0,
            UNIQUE (source, uid)
        );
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
        , label TEXT, task_id INTEGER REFERENCES task(id) ON DELETE SET NULL);
INSERT INTO "session" VALUES(1,'2026-10-03T16:00:00+00:00','2026-10-03T16:50:00+00:00',50,5,'reading',NULL);
INSERT INTO "session" VALUES(2,'2026-10-03T18:00:00+00:00','2026-10-03T18:07:00+00:00',25,5,NULL,NULL);
INSERT INTO "session" VALUES(3,'2026-10-03T21:00:00+00:00','2026-10-03T21:25:00+00:00',25,5,'essay',NULL);
CREATE TABLE setting (key TEXT PRIMARY KEY, value);
INSERT INTO "setting" VALUES('streak_threshold_min',40.0);
CREATE TABLE task (
            id INTEGER PRIMARY KEY,
            title TEXT NOT NULL,
            course TEXT,
            due_at TEXT,   -- UTC timestamp, for items due at a time
            due_date TEXT, -- YYYY-MM-DD, for all-day items
            estimate_min INTEGER,
            status TEXT NOT NULL DEFAULT 'todo' CHECK (status IN ('todo', 'done')),
            done_at TEXT,
            planned_for TEXT, -- YYYY-MM-DD, the day it is on the Today list
            created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
            reminded_at TEXT,
            CHECK (due_at IS NULL OR due_date IS NULL)
        );
INSERT INTO "task" VALUES(1,'Essay','ART 1',NULL,'2026-10-09',90,'todo',NULL,NULL,'2026-10-03T20:00:00Z',NULL);
INSERT INTO "task" VALUES(2,'Laundry',NULL,NULL,NULL,NULL,'done','2026-10-03T20:00:00Z',NULL,'2026-10-03T20:00:00Z',NULL);
CREATE TABLE task_source_link (
            id INTEGER PRIMARY KEY,
            task_id INTEGER NOT NULL REFERENCES task(id) ON DELETE CASCADE,
            source TEXT NOT NULL, -- such as 'canvas'
            source_uid TEXT NOT NULL,
            last_seen_at TEXT NOT NULL,
            removed_at TEXT,
            UNIQUE (source, source_uid)
        );
COMMIT;
PRAGMA user_version = 2;
PRAGMA foreign_keys = ON;
