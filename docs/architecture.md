# Pet Agent: System design and architecture

Dec 31, 2026 · draft 2, written before the build · what it does is in `spec.md`, how it looks is in `design.md`

This page says how Pet Agent is built: its parts, what each may touch, how data moves, and what happens when something fails. IDs such as N-2 refer to `spec.md`. Nothing here is built yet except the notch test (step 0) and the classifier's training; parts marked "Study Pet" exist in `~/Pet` and are copied in step 1.

## In one minute

- **One app, always running.** macOS starts it at login and restarts it after a crash.
- **Rust decides and stores; the windows only draw.** Every window can be closed and reopened without losing anything.
- **Rules are plain functions.** They get everything they need as input, the time included, so they can be tested without the app.
- **One process may use the internet:** the task fetcher. It starts, downloads, answers and exits. It never sees the database.
- **One SQLite file** holds everything except secrets, which are in the Keychain.

## The whole system

```mermaid
flowchart TD
    LD["launchd<br/>login and crash restart"] --> CORE
    subgraph APP["Pet Agent, one process"]
        NOTCH["Notch window"]
        DRIFT["Drift window<br/>only while needed"]
        UI["App window"]
        MB["Menu bar icon"]
        CORE["Rust core<br/>windows, loops, commands"]
        GATE["Privacy gate"]
        RULES["Rules<br/>modes, keeper, streak, cards, quick add"]
        CLS["Classifier"]
        DB[("pet.db")]
        NOTCH <--> CORE
        DRIFT <--> CORE
        UI <--> CORE
        MB <--> CORE
        CORE --> GATE
        GATE --> DB
        CORE <--> RULES
        CORE <--> CLS
        CORE <--> DB
    end
    MAC["macOS<br/>front app, sound, idle time"] --> CORE
    EXT["Chrome extension"] -->|"Unix socket"| CORE
    CORE <-->|"JSON on stdin and stdout"| TF["Task fetcher, own process"]
    TF -->|"HTTPS, read-only"| NET(["Canvas, Google Calendar"])
    CORE <--> KEY["Keychain"]
```

The classifier is the only model. There is no language model and no agent process.

### Who may touch what

| Part | Database | Internet | Keychain | Page titles and addresses |
| --- | --- | --- | --- | --- |
| Rust core | Yes | No | Yes | Yes, after the gate |
| Rules | No | No | No | Only what is passed in |
| Classifier | No | No | No | Site and title, allowed pages only |
| Windows | Through commands | No | No | Only what a command returns |
| Task fetcher | No | Yes | No; it is handed what one sync needs | No |
| Chrome extension | No | No | No | Yes; it sends them and keeps none |

## Code layout

Step 1 copies Study Pet's folders. New files are marked.

```text
src/                    windows, TypeScript, no state of their own
  notch/                NEW  resting strip and cards
  drift/                NEW  the pet in the middle of the screen
  app/                  Day, Tasks, Wrap up, Settings (was panel/)
src-tauri/src/
  main.rs               picks a role: --fetch, --resident or launcher
  lib.rs                startup, loops, list of commands
  launch.rs             NEW  LaunchAgent file, hand-over, crash counter
  tray.rs               NEW  menu bar icon
  wake.rs               NEW  sleep and wake notifications, for the loops
  notch.rs              NEW  the only code that talks to AppKit about the panels
  cards.rs              NEW  stores cards, tells the windows
  classifier.rs         NEW  loads the weights, scores one page
  monitor.rs            front app every 5 s, built-in privacy gate
  browser.rs            Chrome link, look-away, idle time
  modes.rs, tasks.rs, feeds.rs, session.rs, db.rs, keychain.rs
  fetcher.rs, ics.rs    the task fetcher
  rules/
    labels.rs  drift.rs  streaks.rs  quick_add.rs
    cards.rs            NEW  which card, and when
extension/              Chrome, with its own ID and host name
training/               Python, never needed to run the app
```

## Starting and staying on

One program has three roles, chosen in `main.rs`.

| Started as | By | Does |
| --- | --- | --- |
| `--resident` | launchd | Is the app |
| No argument | The user's double-click | Starts the resident copy, asks it to show its window, exits |
| `--fetch` | The core | One download, then exits |

```mermaid
sequenceDiagram
    participant U as User
    participant L as Launcher
    participant D as launchd
    participant R as Resident app
    U->>L: double-click
    opt first time, no pet.db yet
        L->>U: one sentence: it stays on and starts at login
    end
    L->>L: write the LaunchAgent file if missing or out of date
    L->>D: bootstrap, then kickstart
    D->>R: start with --resident, if not running
    L->>L: wait until the app's socket answers
    L->>R: single-instance plugin: show the window
    L->>L: exit
```

- **The launcher waits before it loads the single-instance plugin.** The first copy to load that plugin becomes "the running one". A launcher that loaded it too early would take the resident's place, and the resident would exit. If no copy answers in time, the launcher becomes the app itself, so a double-click always gives the user the pet.
- **The LaunchAgent file is the "Stay on" setting (A-5).** File present means on. With it off, a double-click runs the app as an ordinary one. Turning it off deletes the file but does not unload the job, because unloading would end the running app; the job is gone at the next login.
- **Exit codes matter.** Quit ends with code 0, which macOS leaves alone. Anything else is restarted, at most once every 10 s (launchd's default).
- **Cmd+Q needs its own menu.** Tauri's ready-made Quit item ends the app directly, without the event that could stop it. The app menu therefore gets its own item on Cmd+Q that hides the window (A-6), and a "Quit Pet Agent" without a shortcut (A-4).
- **Hiding the window gives the keyboard back.** The pet is still a window of the app, so macOS would keep the app in front. `hide_panel` therefore hides the whole app and shows it again without activating it; a pet the user hid stays hidden.
- **A panic in any thread ends the app,** because release builds use `panic = "abort"`. That is wanted: macOS restarts it clean.
- **Crash loop.** A small file, `pet.db.starts`, holds how many starts in a row came within 90 seconds of the one before. At 3, the app starts without the Chrome link and the sync, and the icon says so (A-11). At 10 it shows a message and ends with code 0, so macOS leaves it. The count is made before the windows are, and Quit clears it.
- **A restart must not take the keyboard.** Each new web view brings its app to the front, so a copy started by launchd is a "prohibited" app until its windows are made.

## Inside the running app

| Thread | Wakes | Does |
| --- | --- | --- |
| Main | On events | Windows, tray, AppKit calls, ordinary commands |
| Monitor | Every 5 s | Front app, gate, sound, keeper |
| Minute loop | Every 60 s, on wake | Cards that are due, finished days, streak |
| Sync | At launch, every 30 min, on wake, on "Sync now" | Runs the fetcher once per source |
| Chrome link | On each message | One thread per connected Chrome profile |

- **Wake (A-9):** macOS's "did wake" notification pokes the sync and minute threads through a channel. They wait on that channel, with a time limit, instead of sleeping. A feed that cannot be reached right after a wake or a start keeps its last status and is tried again after 15, 30 and 60 seconds; only the last try shows the error.
- **Time asleep:** samples more than 15 seconds apart are never joined, and none is taken in the 15 seconds after "will sleep". So a sleep is never inside a span, however short it was.
- **Look-away (A-10):** its end time is in `setting` (`away_until`) and is read before the monitor and the Chrome link start. It is never more than 15 minutes ahead, also if the clock was set back.
- **One lock on the database,** held for one statement or transaction at a time.
- **Never wait for the main thread while holding that lock.** Ordinary commands run on the main thread and may be waiting for the same lock, so the app would freeze.

### Commands and events

Windows call **commands**; the core sends **events**. Study Pet's commands stay, except `toggle_panel`. Names of new ones are a proposal.

| New command | For |
| --- | --- |
| `place_notch(width, height)` | Sizes the panel to the black shape, returns the real notch size |
| `open_task(id)` | Opens a task's page, if it is `https` (built in step 3.1) |
| `card_state`, `answer_card(id, answer)`, `shrink_card(id)`, `show_cards` | Cards |
| `open_app` | A click on the resting notch |
| `fix_page(span, mode)`, `fixes(delete)` | Learning (L-1, L-2) |
| `stay_on(set)` | The off switch (A-5) |

| Event | Carries | Status |
| --- | --- | --- |
| `drift` | Keeper on or off, ladder step, mode, sound | Study Pet |
| `streak`, `tasks`, `keeper`, `away` | As in Study Pet | Study Pet |
| `card` | The open card or none, and how many wait | New; replaces `reminder` |
| `break` | The break suggestion | Study Pet |

An event always carries the whole current state, and a window asks for it once when it loads. A missed event can then never leave a window wrong for long.

## Main flows

### 1. What is in front

```mermaid
flowchart LR
    A["Front app<br/>every 5 s"] --> P{"Looking away<br/>or nobody there?"}
    X["Allowed page<br/>from Chrome"] --> P
    P -->|yes| Z["Drop it"]
    P -->|no| G{"Private?"}
    G -->|yes| T["Store time only"]
    G -->|no| S["Store the name"]
    S --> C["Classifier<br/>mixed or unknown sites"]
    S --> K["Keeper"]
    C --> K
    K --> N["Notch: glance,<br/>card or jump"]
```

The gate comes before storage, so a Private name is never written and then removed (PR-1).

**Which mode wins,** strongest first, in `rules/labels.rs`:

1. Private
2. What the user declared
3. A fix for this page (L-1)
4. A learned answer for the site or app
5. The built-in list, unless the site is mixed (`MIXED`, and `TEMPTING` for Reddit, which stays drift until something above or below knows the page)
6. The classifier, when at least 60% sure
7. Unknown

### 2. The classifier

- **File:** `training/` exports words, weights and cutoff as `model.json`. It goes in the app's data folder with owner-only access, and never in the code or the download, because it holds words from page titles. It also holds the author's own mixed, Life and Study sites from `data/sites.json`.
- **No file, or a broken one:** the app runs on rules, and the rest is "unknown".
- **When:** once, when a page on a mixed or unknown site is stored or its title changes. Never on every sample.
- **Input:** site, title, and the titles from the 10 minutes before, prepared as in training.
- **The guess is saved with the page,** with how sure it was. A later model then does not rewrite old days and their streak.
- **The rules stay pure.** The core asks the classifier and passes the guess in.
- **Check:** Rust must give the same answer as Python on every labeled visit, with confidence within 0.0001. That is the limit `export_onnx.py` already uses.

### 3. A card

```mermaid
stateDiagram-v2
    [*] --> Waiting: a reason appears
    Waiting --> Open: the rules pick it
    Open --> Waiting: 15 s without an answer
    Waiting --> Open: the user clicks the notch
    Open --> Answered: a button
    Waiting --> Gone: the reason is gone
    Open --> Gone: the reason is gone
    Answered --> [*]
    Gone --> [*]
```

- **Making one:** the minute loop, a sync or the classifier adds a row. Each row has a unique key such as `due:42:2026-12-31`, so "once a day per task" holds even after a crash.
- **Picking one:** `rules/cards.rs` takes the waiting cards, the keeper, full screen and today's count, and returns one card or none (N-4). It runs after anything that could change the answer.
- **The text is built when shown,** from the task itself, so a renamed or finished task is never shown wrong.
- **Drift and "welcome back" are not stored.** They are about this moment, and after a restart the keeper starts from off.
- **Start** opens the task's address only if it is `https`, because the address comes from a feed. With no address, it opens the task in the app.

### 4. A feed sync

The same as Study Pet: one fetcher process per source, 2 minutes at most, one transaction per source. A process that cannot start, crashes or hangs is run once more (A-11); an answer that is an error is not. An error stores nothing and shows on that source only. New: a task may bring a page address.

## The notch window

What step 0 showed on the real Mac, and what step 3 must keep:

| Rule | Why |
| --- | --- |
| A non-activating panel (`tauri-nspanel`) that can never become the key or main window | Clicks must not take the keyboard (N-2) |
| `.focused(false)` on its web view | Without it, all 10 test clicks took the keyboard; with it, none of 8 did |
| `.accept_first_mouse(true)` | The first click presses the button |
| The window is exactly as big as the black shape | Clicks beside it reach the app below |
| Grow the window before the opening animation, shrink it after the closing one | The shape is never cut off |
| Ask macOS for the notch size | It differs between Macs; with no notch, use 185 × 32 at the top center |
| Joins all Spaces and full screen | P-1 |

The drift pet is a second panel with the same rules. It is made at step 3 of the ladder and closed when the user is back, or after a minute.

**Screens change** when a display is plugged in or the lid closes. The notch test only looks when it opens or closes a card. Step 3 must also listen for macOS's screen-change notification.

## Data

One file, `pet.db`, in `~/Library/Application Support/com.hiennguyen.petagent`. Times are UTC; days are the laptop's local days.

```mermaid
erDiagram
    task ||--o{ task_source_link : "came from"
    task ||--o{ session : "old focus blocks"
    task ||..o{ card : "is about"
    activity_span ||..o{ mode_fix : "same site and title"
    app_rule ||..o{ app_span : "labels"
    app_rule ||..o{ activity_span : "labels"
```

Solid lines are real foreign keys. Dotted ones are matched by value.

**Changes from Study Pet's version 3,** made in numbered steps inside transactions:

| Table | Change |
| --- | --- |
| `mode_declaration`, `app_rule` | Accept `life`. SQLite cannot edit a `CHECK`, so each table is rebuilt and its rows copied |
| `task` | Add `url` |
| `activity_span` | Add `guess` and `sure`, from the classifier |
| `card` | New |
| `mode_fix` | New |
| `preset` | Dropped |

```sql
CREATE TABLE card (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,   -- 'due:42:2026-12-31': one card per reason
    kind TEXT NOT NULL CHECK (kind IN ('tasks', 'due', 'submitted', 'page')),
    about TEXT,                 -- a task's id, or the page's activity_span id
    show_at TEXT NOT NULL,      -- moved by "Remind me later"
    answer TEXT,                -- NULL while it waits
    closed_at TEXT              -- answered, or its reason is gone
);
CREATE TABLE mode_fix (
    id INTEGER PRIMARY KEY,
    domain TEXT NOT NULL,
    title TEXT NOT NULL,
    near TEXT NOT NULL,         -- titles from the 10 minutes before, as the classifier reads them
    mode TEXT NOT NULL CHECK (mode IN ('study', 'work', 'relax', 'life')),
    fixed_at TEXT NOT NULL,
    UNIQUE (domain, title)      -- the newest fix wins
);
```

A change to the built-in lists needs its own numbered step, which removes the `day_total` rows of the days it touches; step 5 does this for the lists of step 3.1.

A fix or a new app rule empties `day_total`, so finished days are counted again. Study Pet already does this for rules.

**Moving the history:** Pet Agent copies Study Pet's file and runs the same numbered steps on it, so there is no separate import code. Saved feed entries are cleared from the copy, because their secrets are in Study Pet's Keychain entries. Pet Agent's own `mode_fix` rows are put back afterwards. Saved day totals are removed only for days with a site whose built-in label changed.

**Secrets:** feed addresses and the Google token are in the Keychain under `com.hiennguyen.petagent`. The database is not encrypted.

## When things fail

| What fails | What the user sees | What happens |
| --- | --- | --- |
| The app crashes | The pet is back in about 10 s | launchd restarts it; waiting cards are in the database |
| It crashes at every start | The icon shows trouble | Starts with fewer parts after 3 tries |
| A download fails or hangs | That source's error and last good sync | The fetcher is ended and run once more; after that the next sync tries again |
| Chrome or the extension is closed | Apps are still noted, pages are not | The extension tries again every 30 s |
| No Accessibility permission | Settings explains it | Password fields outside Chrome are not detected |
| No model file | More time is "unknown" | The rules decide alone |
| The notch window breaks after a macOS update | The icon still opens the app | Only `notch.rs` needs fixing |
| A database upgrade fails | The app says so and stops upgrading | The transaction is undone; a copy is made before each upgrade |

## Security

- **Feeds and page titles are untrusted text.** Windows show them as text, never as HTML, and the content security policy allows only the app's own files. Study Pet has no such policy; the notch test does, and its policy is the starting point.
- **The Chrome socket** can be opened only by the same user. Another program running as that user could still send made-up pages. Accepted, as in Study Pet.
- **Only the fetcher has network code.** The core must not gain an HTTP client.
- **Errors and logs** never include feed addresses, tokens or page titles.

## How it is tested

| What | How |
| --- | --- |
| Rules, cards included | Unit tests beside the code, with a made-up clock |
| Database steps | Upgrade a version 3 file with made-up rows, and compare the rows after |
| Fetcher | Study Pet's sample feeds and its process test |
| Classifier | Same answers as Python on the labeled visits; run locally, since the labels are private |
| Notch: keyboard, Spaces, full screen | By hand, with the step 0 list. The screen-control tool could not click an app like this |
| Staying on | By hand: restart, forced kill, a night asleep, Quit |
| CPU and memory | Measured over a full day (A-12) |

## What each build step adds

| Step | Parts of this page |
| --- | --- |
| 0 · Notch test | **Done Dec 31, 2026.** The notch window rules |
| 1 · New home | Code layout, identity, drop `preset` |
| 2 · Always on | `launch.rs`, `tray.rs`, wake, stored look-away |
| 3 · Notch and cards | `notch.rs`, `cards.rs`, `rules/cards.rs`, the three windows, Life, `card`, task addresses |
| 3b · Classifier | `classifier.rs`, `mode_fix`, `guess` and `sure` |
| 4 · Take over | Moving the history |

## Found while writing this

These need a change in the spec or the code, or a check before building on them.

| # | Finding | Suggestion |
| --- | --- | --- |
| 1 | The app's site lists and the labeling rules disagree: LinkedIn is Work in Study Pet but always Life in `labeling.md`. `training/` also has mixed and Life lists the app lacks | **Decided:** the labeling rules win. Move the general lists into `rules/labels.rs` in step 3, with Life; the author's own sites come with `model.json` in step 3b |
| 2 | The spec says the notch panel uses `objc2`; the version that passed uses `tauri-nspanel` on top of it | Keep `tauri-nspanel`. It relies on a private macOS call, so retest after each macOS update |
| 3 | The spec did not say where the classifier's guess is kept | **Decided:** save it with the page, as above |
| 4 | A fix matches the exact title. Titles with a changing number, such as "(3) Inbox", will not match again | Start simple; strip leading counters if it happens often |

**To check early**

| Question | In step |
| --- | --- |
| Does the Accessibility permission hold when launchd starts the app? | 2 |
| ~~Does a double-click start a second copy, or does macOS only wake the running one?~~ It only wakes the running one (Tauri's `Reopen`). Both show the window | 2, done |
| How can the app tell that another app is in full screen? Cards need it | 3 |
| Where does a Canvas feed's address lead? In Study Pet's sample feed it is a calendar page, not the assignment itself, so the fetcher builds the assignment's address from the course and assignment numbers. Check one against the real feed | 3 |

## Decided on Dec 31, 2026

- Moving the history keeps Pet Agent's page fixes and replaces its other test data.
- The classifier's guess is saved with each page, so old days never change.
- The author's trained classifier is the only model, so the agent is dropped.
- LinkedIn is Life. Only old days that conflict with the new rules are counted again.
