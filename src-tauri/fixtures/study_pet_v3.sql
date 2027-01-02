-- Study Pet's file after a life from its first commit to its last, c2768c5: the first timer's times end in +00:00.
-- Made-up rows, written with the statements of Study Pet's own commits.
PRAGMA foreign_keys = OFF;
BEGIN TRANSACTION;
CREATE TABLE activity_span (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT NOT NULL,
            domain TEXT NOT NULL,
            url TEXT NOT NULL,        -- without its #fragment
            title TEXT NOT NULL
        );
INSERT INTO "activity_span" VALUES(1,'2026-10-08T14:00:00Z','2026-10-08T14:40:00Z','github.com','https://github.com/a','A repo');
INSERT INTO "activity_span" VALUES(2,'2026-12-20T14:00:00Z','2026-12-20T15:00:00Z','github.com','https://github.com/a','A repo');
CREATE TABLE app_rule (
            key TEXT PRIMARY KEY,     -- a site, or an app's bundle ID (its name if it has none), in lower case
            name TEXT NOT NULL,       -- as shown to the user
            mode TEXT CHECK (mode IN ('study', 'work', 'relax', 'private')), -- NULL: asked, not answered yet
            asked_at TEXT             -- when the pet brought it up; NULL if the user answered unasked
        );
INSERT INTO "app_rule" VALUES('github.com','github.com','study',NULL);
INSERT INTO "app_rule" VALUES('a.example','a.example',NULL,'2026-10-08T12:00:00Z');
CREATE TABLE app_span (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT NOT NULL,
            app TEXT NOT NULL,        -- the name the Dock shows
            bundle_id TEXT            -- such as 'com.apple.Safari'; some programs have none
        );
INSERT INTO "app_span" VALUES(1,'2026-10-08T14:00:00Z','2026-10-08T15:00:00Z','Google Chrome','com.google.Chrome');
INSERT INTO "app_span" VALUES(2,'2026-12-20T14:00:00Z','2026-12-20T15:00:00Z','Google Chrome','com.google.Chrome');
INSERT INTO "app_span" VALUES(3,'2026-12-20T15:00:00Z','2026-12-20T15:30:00Z','Private',NULL);
CREATE TABLE audio_span (
            id INTEGER PRIMARY KEY,   -- PR-11: that sound was on, and when; never what was playing
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT NOT NULL
        );
INSERT INTO "audio_span" VALUES(1,'2026-10-08T14:00:00Z','2026-10-08T14:00:00Z');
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
INSERT INTO "calendar_event" VALUES(1,'google','g-1','Lecture','2026-10-05T14:00:00Z','2026-10-05T15:00:00Z',0);
CREATE TABLE day_total (
            day TEXT PRIMARY KEY,        -- a finished local day, YYYY-MM-DD
            study_secs INTEGER NOT NULL, -- as backend/modes.py labeled it; every row goes when a rule changes
            work_secs INTEGER NOT NULL
        );
INSERT INTO "day_total" VALUES('2026-12-20',3600,0);
CREATE TABLE mode_declaration (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT,            -- NULL while it is in force
            mode TEXT NOT NULL CHECK (mode IN ('study', 'work', 'relax'))
        );
INSERT INTO "mode_declaration" VALUES(1,'2026-10-08T12:00:00Z','2026-10-09T04:00:00Z','work');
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
INSERT INTO "session" VALUES(4,'2026-10-05T14:00:00+00:00','2026-10-05T14:45:00+00:00',45,5,'essay',1);
INSERT INTO "session" VALUES(5,'2026-10-06T14:00:00+00:00','2026-10-06T14:30:00+00:00',30,5,NULL,NULL);
INSERT INTO "session" VALUES(6,'2026-10-08T17:00:00+00:00','2026-10-08T17:50:00+00:00',50,5,'essay',1);
INSERT INTO "session" VALUES(7,'2026-10-13T12:30:00+00:00','2026-10-13T12:55:00+00:00',25,5,NULL,NULL);
CREATE TABLE setting (key TEXT PRIMARY KEY, value);
INSERT INTO "setting" VALUES('streak_threshold_min',40.0);
INSERT INTO "setting" VALUES('hidden_courses','["ART 2"]');
INSERT INTO "setting" VALUES('auto_since','2026-10-13');
INSERT INTO "setting" VALUES('sounds','0');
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
INSERT INTO "task" VALUES(1,'Essay','ART 1',NULL,'2026-10-09',90,'todo',NULL,NULL,'2026-10-03T20:00:00Z',NULL,NULL);
INSERT INTO "task" VALUES(2,'Laundry',NULL,NULL,NULL,NULL,'done','2026-10-03T20:00:00Z',NULL,'2026-10-03T20:00:00Z',NULL,NULL);
INSERT INTO "task" VALUES(3,'Quiz 1','ART 1','2026-10-08T03:59:00Z',NULL,NULL,'todo',NULL,NULL,'2026-10-05T12:00:00Z','2026-10-05T12:00:00Z',NULL);
INSERT INTO "task" VALUES(4,'Lab 1','ART 1',NULL,'2026-10-06',NULL,'todo',NULL,NULL,'2026-10-05T12:00:00Z',NULL,'2026-10-05T12:00:00Z');
CREATE TABLE task_source_link (
            id INTEGER PRIMARY KEY,
            task_id INTEGER NOT NULL REFERENCES task(id) ON DELETE CASCADE,
            source TEXT NOT NULL, -- such as 'canvas'
            source_uid TEXT NOT NULL,
            last_seen_at TEXT NOT NULL,
            removed_at TEXT,
            UNIQUE (source, source_uid)
        );
INSERT INTO "task_source_link" VALUES(1,3,'canvas','event-assignment-1','2026-10-05T12:00:00Z',NULL);
INSERT INTO "task_source_link" VALUES(2,4,'canvas','event-assignment-2','2026-10-05T12:00:00Z',NULL);
COMMIT;
PRAGMA user_version = 3;
PRAGMA foreign_keys = ON;
