-- A Study Pet database at version 3: the schema its code makes, with made-up rows in every table.
PRAGMA foreign_keys = OFF; -- the tables are in alphabetical order, not in the order they need each other
BEGIN TRANSACTION;
CREATE TABLE activity_span (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT NOT NULL,
            domain TEXT NOT NULL,
            url TEXT NOT NULL,        -- without its #fragment
            title TEXT NOT NULL
        );
INSERT INTO "activity_span" VALUES(1,'2026-12-30T01:00:00Z','2026-12-30T01:10:00Z','example.com','https://example.com/a','A page');
CREATE TABLE app_rule (
            key TEXT PRIMARY KEY,     -- a site, or an app's bundle ID (its name if it has none), in lower case
            name TEXT NOT NULL,       -- as shown to the user
            mode TEXT CHECK (mode IN ('study', 'work', 'relax', 'private')), -- NULL: asked, not answered yet
            asked_at TEXT             -- when the pet brought it up; NULL if the user answered unasked
        );
INSERT INTO "app_rule" VALUES('com.apple.preview','Preview','study',NULL);
INSERT INTO "app_rule" VALUES('example.com','Example',NULL,'2026-12-30T01:00:00Z');
CREATE TABLE app_span (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT NOT NULL,
            app TEXT NOT NULL,        -- the name the Dock shows
            bundle_id TEXT            -- such as 'com.apple.Safari'; some programs have none
        );
INSERT INTO "app_span" VALUES(1,'2026-12-30T01:00:00Z','2026-12-30T01:10:00Z','Preview','com.apple.Preview');
CREATE TABLE audio_span (
            id INTEGER PRIMARY KEY,   -- PR-11: that sound was on, and when; never what was playing
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT NOT NULL
        );
INSERT INTO "audio_span" VALUES(1,'2026-12-30T01:00:00Z','2026-12-30T01:10:00Z');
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
INSERT INTO "calendar_event" VALUES(1,'google','uid-1','Lecture','2026-12-30T21:00:00Z','2026-12-30T22:00:00Z',0);
CREATE TABLE day_total (
            day TEXT PRIMARY KEY,        -- a finished local day, YYYY-MM-DD
            study_secs INTEGER NOT NULL, -- as rules/labels.rs labeled it; every row goes when a rule changes
            work_secs INTEGER NOT NULL
        );
INSERT INTO "day_total" VALUES('2026-12-30',3600,600);
CREATE TABLE mode_declaration (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT,            -- NULL while it is in force
            mode TEXT NOT NULL CHECK (mode IN ('study', 'work', 'relax'))
        );
INSERT INTO "mode_declaration" VALUES(1,'2026-12-30T01:00:00Z','2026-12-30T02:00:00Z','work');
CREATE TABLE preset (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            focus_min INTEGER NOT NULL,
            break_min INTEGER NOT NULL
        );
INSERT INTO "preset" VALUES(1,'25/5',25,5);
INSERT INTO "preset" VALUES(2,'50/10',50,10);
CREATE TABLE session (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL,
            ended_at TEXT,
            planned_min INTEGER NOT NULL,
            break_min INTEGER NOT NULL
        , label TEXT, task_id INTEGER REFERENCES task(id) ON DELETE SET NULL);
INSERT INTO "session" VALUES(3,'2026-10-01T00:00:00Z','2026-10-01T00:50:00Z',50,10,'reading',7);
CREATE TABLE setting (key TEXT PRIMARY KEY, value);
INSERT INTO "setting" VALUES('auto_since','2026-10-13');
INSERT INTO "setting" VALUES('streak_threshold_min',40);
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
            reminded_at TEXT, hidden_at TEXT,
            CHECK (due_at IS NULL OR due_date IS NULL)
        );
INSERT INTO "task" VALUES(7,'Homework 3','MATHEMTC 101',NULL,'2026-12-31',120,'todo',NULL,NULL,'2026-12-01T00:00:00Z',NULL,NULL);
INSERT INTO "task" VALUES(9,'Old lab',NULL,NULL,NULL,NULL,'done','2026-11-02T01:00:00Z',NULL,'2026-11-01T00:00:00Z',NULL,'2026-11-03T00:00:00Z');
CREATE TABLE task_source_link (
            id INTEGER PRIMARY KEY,
            task_id INTEGER NOT NULL REFERENCES task(id) ON DELETE CASCADE,
            source TEXT NOT NULL, -- such as 'canvas'
            source_uid TEXT NOT NULL,
            last_seen_at TEXT NOT NULL,
            removed_at TEXT,
            UNIQUE (source, source_uid)
        );
INSERT INTO "task_source_link" VALUES(1,7,'canvas','event-assignment-1','2026-12-30T00:00:00Z',NULL);
COMMIT;
PRAGMA user_version = 3;
PRAGMA foreign_keys = ON;
