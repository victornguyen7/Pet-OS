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
  card.ts               NEW  a card as Rust sends it, and the one call that answers it
  pet/                  one page for the pet's three windows: the strip in the notch, and in the middle of the screen a card and the pet
  panel/                the app window: Day, Tasks, Wrap up, Settings. timeline.ts has the hours of a day, with its test
  font.css              the letters, for every window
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
  import.rs             NEW  brings in Study Pet's history, once
  fetcher.rs, ics.rs    the task fetcher
  rules/
    labels.rs  drift.rs  streaks.rs  quick_add.rs
    pet.rs              NEW  how the pet looks, what it says, and whether it is in the notch or the middle
    cards.rs            NEW  which card, when, and what it says
extension/              Chrome, with its own ID and host name
training/               Python, never needed to run the app
tools/measure_day.py    measures the app over a day (A-12)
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
- **Hiding the window gives the keyboard back.** The pet is still a window of the app, so macOS would keep the app in front. `hide_panel` therefore hides the whole app and shows it again without activating it. The pet's windows are left out of that (`canHide` is off), so they do not blink, and Cmd+H leaves them too.
- **A panic in any thread ends the app,** because release builds use `panic = "abort"`. That is wanted: macOS restarts it clean.
- **Crash loop.** A small file, `pet.db.starts`, holds how many starts in a row came within 90 seconds of the one before. At 3, the app starts without the Chrome link and the sync, and the icon says so (A-11). At 10 it shows a message and ends with code 0, so macOS leaves it. The count is made before the windows are, and Quit clears it.
- **A restart must not take the keyboard.** A copy started by launchd is a "prohibited" app until the app window is made. The pet's windows come after that, also in the middle of work, and rely on `.focused(false)`: since wry 0.58.3 a web view brings its app to the front only if it is visible and focused.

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

Windows call **commands**; the core sends **events**. Study Pet's commands stay, except `toggle_panel`. Names of new ones are a proposal unless marked as built.

| New command | For |
| --- | --- |
| `place_notch(width, below)` | Sizes the strip's window to the black shape; `below` is counted from the notch down, and 0 and 0 mean at rest. Returns the shape's size and the notch's height (built in step 3.2) |
| `pet` | Has the `pet` event sent, for a window that has just loaded (built in step 3.2). It is sent from the main thread's queue, so it comes after Tauri's own registration of the page's listener |
| `open_task(id)` | Opens a task's page, if it is `https` (built in step 3.1) |
| `answer_card(id, title, answer)` | A button on a card, with the card's title as it was shown. Id 0 is the drift card (built in step 3.3) |
| `cards` | Every card that waits, for the app window (built in step 3.3) |
| `end_break` | "End the break", in the app window and the menu bar icon's menu (built in step 3.4) |
| `open_app` | A click on the notch: brings the most urgent card back, or opens the app if none waits (steps 3.2 and 3.3) |
| `pages_today`, `fix_page(span, title, site, mode)`, `fixes(forget)` | Learning (L-1, L-2), built in step 3b |
| `model_status` | One sentence for Settings: whether a model is in use, and if not, why (built in step 3b) |
| `stay_on(set)` | The off switch (A-5) |
| `study_pet(bring)` | What was brought in from Study Pet, or nothing; `bring` is the click that does it (built in step 4) |

| Event | Carries | Status |
| --- | --- | --- |
| `pet` | Pose, headphones, light, words, notch or middle, the open card or none, how many more wait, and whether the user is on a break (for the app window) | Built in steps 3.2 to 3.4; replaces `drift`, `reminder`, `break`, `away` and `keeper` |
| `screens` | Nothing: the screens changed, and the strip asks for its place again | Built in step 3.2 |
| `streak`, `tasks` | As in Study Pet | Study Pet |
| `task` | A task's id: the app window shows it in its list. For "Start" and "Back to ..." without a page | Built in step 3.3 |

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

The author's own sites stand in the model file and act as lists, one step above 5: the longest name wins, and "mixed" sends the page to the classifier.

**The keeper gets the same answer, handed in with the page.** So a page guessed or fixed as Study or Work earns time, one that is Relax is drift, and Reddit is drift until the page is known. One difference: a guess of Relax from 60 to 85% (`VERY_SURE`) reaches the keeper as "maybe" (`MaybeRelax`): the ladder stands still on it, and only "Relax in a row" goes on (`Drift` in `rules/drift.rs`). `page_signals` in `modes.rs` does this, the only way a guess gets there; labels, totals and the streak stay at the model's 60%. The keeper, the streak and the privacy gate never ask the model. YouTube's home page, feeds and Shorts stay drift, whatever the fix says.

**A fix needs no 3 minutes:** the page keeps its mode however short it was. With neighbors of the same mode it is one stretch; a short fixed page in something else leaves the label around it as it was.

### 2. The classifier

- **File:** `training/` exports words, weights and cutoff as `model.json`. It goes in the app's data folder with owner-only access, and never in the code or the download, because it holds words from page titles. It also holds the author's own mixed, Life and Study sites from `data/sites.json`.
- **No file, or a broken one:** the app runs on rules, and the rest is "unknown".
- **When:** once, when a page on a mixed or unknown site is stored or its title changes. Never on every sample, and not on a site the user has answered for. About 0.5 ms for each page in a debug build, with the database.
- **The file is read once, at the start:** version 1, 30 MB at most. Its fields are described in `training/export_json.py`. Settings says in words why a file is not used; neither it nor the log ever quotes the file.
- **Input:** site, title, and the titles from the 10 minutes before, prepared as in training.
- **The guess is saved with the page,** with how sure it was and how sure it had to be then (`least`), so a later model with another cutoff does not rewrite old days and their streak. A site from the author's own lists is saved in the same way, without `sure`. So a model file that appears, changes or goes changes no page noted before.
- **How sure it is must be a number.** If a broken file gives none, the page has no guess. Only a plain file of at most 30 MB is read, never a pipe.
- **White space in a title is made one space** before the page is stored. The features do not see the difference, and a line break can then only mean the next name in `near`.
- **When a title changes,** the stretch takes the new one, as before, unless the user labeled the old or the new title, or a card about the stretch waits: then a new stretch starts, so a fix neither loses its time nor gets another page's. A page whose title differs from a labeled one only by a counter of up to three digits in front, "(3) " or "(99+) ", is stored under the labeled title; the classifier still gets the title as it came. **What remains:** other changing titles, such as a timer or a renamed document, are new pages with a guess of their own, and stretches noted before the fix under another counter stay as they were. Changing titles add one stretch, not one for each change. Only a title that goes back and forth between a labeled and another one adds a stretch each time. A page with a timer in its title can be asked about more than once, within the 3 questions a day.
- **The names before a page** are the last three apps and pages that came to the front in those 10 minutes, each for over 5 seconds, without Chrome itself. A Private app is the word "Private", as in training.
- **The rules stay pure.** The core asks the classifier and passes the guess in.
- **Check:** Rust must give the same answer as Python on every labeled visit, with confidence within 0.0001. That is the limit `export_onnx.py` already uses. `training/export_json.py` writes what Python answers to `data/model-check.json`; `cargo test -- --ignored same_answers` compares, and prints counts only. The only letters read differently are ones that Python's older Unicode table does not have.

### 3. A card

```mermaid
stateDiagram-v2
    [*] --> Waiting: a reason appears
    Waiting --> Open: the rules pick it
    Open --> Waiting: 15 s without an answer, or "Remind me later"
    Waiting --> Open: the user clicks the notch
    Open --> Answered: a button
    Waiting --> Gone: the reason is gone
    Open --> Gone: the reason is gone
    Answered --> [*]
    Gone --> [*]
```

- **Making one:** the minute loop, a sync or the classifier adds a row. Each row has a unique key such as `due:42:2026-12-31`, so "once a day per task" holds even after a crash.
- **Picking one:** `rules/cards.rs` takes the waiting cards, the keeper and full screen, and returns one card or none (N-4). `check` in `cards.rs` runs every minute, and right after a sync or a change to a task, a course or a learned answer.
- **Each card opens by itself once** (`opened_at`, also after a restart); then it sits in the notch. A question ("Did you submit it?", a page label) does not open while another card sits there, and "Did you submit it?" opens at most once an hour, so a pile never opens one after the other. Nothing opens with nobody at the Mac. On a break only "Due soon" opens, as while the keeper is on.
- **At most 3 page labels a day** is kept when they are made: the ones that wait and the ones that opened today are never more than 3. One without an answer goes after the end of the next day, so old ones never block new ones; it is not made again, but the app window still asks on any day the app or site is used.
- **Tasks left** is due today first, the most urgent on top, then overdue, the newest first. It shows three and then "+4 more", so old tasks can never hide today's. Tasks that are gone from their source are left out.
- **A deleted task** gives its number to the next one (SQLite). Until Study Pet's history is in, a typed one is only hidden, and the import deletes it. `delete_row` in `tasks.rs`, the only way a task is deleted, closes its cards and takes their keys away, so the new task starts without any.
- **In the app window** page labels are under "Pages to label", with Private as a fifth answer: today's unknown apps and sites, and the cards of earlier days. All other cards are under "Waiting for you", above everything else in Day.
- **Answering:** Rust builds the card again and takes only a button it has now. So a second click, or "Start" for a task that is no longer the most urgent, changes nothing. The answer, and the task or rule it changes, are one transaction; then the card goes.
- **15 seconds** are looked at with the 5-second samples, so a card is open for 15 to 20. Under the pointer it stays. Rust asks macOS where the pointer is, because a page hears of it only in the window with the keyboard.
- **Full screen** is `currentSystemPresentationOptions`: macOS tells every app whether the one in front is in full screen or hides the menu bar. It needs no permission.
- **The text is built when shown,** from the task itself, so a renamed or finished task is never shown wrong.
- **Drift and "welcome back" are not stored.** They are about this moment, and after a restart the keeper starts from off. They are in `rules/pet.rs`.
- **"Back to ..."** keeps the pet quiet until the drift is 2 minutes longer. Then it speaks again: from the notch before 5 minutes of drift, in the middle for a minute from then on. The site block at 10 minutes does not wait for it.
- **"I'm on a break"** turns the keeper off. It comes back on by its own rule, after 5 minutes of Study or Work, and that ends the break; so does midnight. The end of the day is kept in `setting` (`break_until`), so the break holds over a restart. The menu bar icon's menu says "On a break: no nudges until you study or work again", with "End the break" below it, and Day says the same. Ending it does not turn the keeper on; that is still its own rule.
- **A page label is about one page** on a mixed site, when the classifier was not sure of it for 3 minutes of the day. The best guess is outlined and in words. The answer is a fix, never a rule for the site, and Private is not offered. On a site without a rule the card asks about the whole site, as before.
- **One random page a day** is the test for L-4. It is one of yesterday's pages that the classifier was asked about, sure or not, each with the same chance, and it takes the first of the three places. The card shows no guess, because that would pull the answer toward it. The answer is a fix with `test` = 1. Only the first answer about a page can be the test. A page that is fixed already is not chosen, and one fixed in Day while its card waits takes the card away and is no test: the guess was in view. So the test has fewer of the mistakes the user notices; L-4 must not read it as the share of right guesses without counting the other fixes too. Day leaves a page out of "Pages today" while its test card waits. **What remains,** accepted: the guess may have been seen before, if the page was labeled and then forgotten, was labeled under another counter, or had a card with the guess the day before.
- **One page waits on one card** (`one_card_a_page`): a page that waits is not asked about again, and if a stretch takes the title of a page that waits, the test stays, else the older card.
- **A label is only for the page that was shown.** The click sends the title back. If the stretch has another one now, apart from a counter in front, Rust refuses it. The window then shows the page as it is, with "the page has changed".
- **A card about a page** holds only the number of a stretch, `span:12` or `test:12`, never a title. It goes when the page is fixed, when its site is answered for, or when its site becomes Private.
- **Start** opens the task's address only if it is `https`, because the address comes from a feed. With no address, it opens the task in the app.

### 4. A feed sync

The same as Study Pet: one fetcher process per source, 2 minutes at most, one transaction per source. A process that cannot start, crashes or hangs is run once more (A-11); an answer that is an error is not. An error stores nothing and shows on that source only. New: a task may bring a page address.

## The notch window

What step 0 showed on the real Mac, and what `notch.rs` keeps:

| Rule | Why |
| --- | --- |
| A non-activating panel (`tauri-nspanel`) that can never become the key or main window | Clicks must not take the keyboard (N-2) |
| `.focused(false)` on its web view | Without it, all 10 test clicks took the keyboard; with it, none of 8 did |
| `.no_activate(true)` on the strip, not on the drift pet | Without it, a start with `--resident` took the keyboard. It makes the app "prohibited" for macOS while the window is made, then puts the old policy back. On the drift pet it would take the keyboard from an open app window |
| `.accept_first_mouse(true)` | The first click presses the button |
| The window is exactly as big as the black shape | Clicks beside it reach the app below |
| Grow the window before the opening animation, shrink it after the closing one | The shape is never cut off |
| Ask macOS for the notch's size and place | They differ between Macs. The screen with a notch is used, also when another one is the main screen. With no notch anywhere, it is the main screen, with 185 × 32 at the top center |
| Joins all Spaces and full screen | P-1 |

In the middle there are two more panels with the same rules: the card, 420 × 156 and black all over, and the pet below it, which lets every click through (`setIgnoresMouseEvents`). So nothing see-through is in the way of the app below. They are made at step 3 of the ladder and closed when the user is back or answers, or after a minute. The minute is counted by the clock, so it also ends when no samples come. They sit in the middle of the screen with the keyboard, which may be another one than the notch's.

**`rules/pet.rs` decides, the page draws.** Every sample, note and reminder goes to one place (`tell` in `notch.rs`), which works out the whole look and sends it only if it changed. It is sent from the main thread, as it is at that moment, so an older look never arrives last. Something new to say brings a hidden pet back, as in Study Pet.

**Screens change** when a display is plugged in or the lid closes. `notch.rs` listens for macOS's notification, moves the card and the pet in the middle, and has the strip's page ask for its place again.

## The app window

- **It is see-through, and the page draws its shape** (`transparent` in `tauri.conf.json`, `body::before` in `panel.css`), because macOS alone decides how round an ordinary window is. The title bar is only an overlay: macOS's three buttons stay.
- **The top edge moves it** (`data-tauri-drag-region`). That needs the two permissions in `capabilities/app-window.json`, for this window only.
- **A list that is drawn again keeps the keyboard focus:** `redraw` in `main.ts` finds the same button by its key, and if it is gone, gives the focus to the list. So a second Return never presses the next row's button.
- **Day and Wrap up draw a day with the same function** (`drawDay`), from `modes_day`. The timeline uses only each stretch's start, end and mode, never its names.
- **Nothing is made from a string of HTML.** Names and titles are only ever set as text.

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
| `activity_span` | Add `guess`, `sure` and `least`, from the classifier (step 7), and an index by start, as for `app_span`, and by page |
| `card` | New; `opened_at` is added in step 6 |
| `mode_fix` | New, in step 7 |
| `preset` | Dropped |

```sql
CREATE TABLE card (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,   -- 'due:42:2026-12-31': one card per reason
    kind TEXT NOT NULL CHECK (kind IN ('tasks', 'due', 'submitted', 'page')),
    about TEXT,                 -- a task's id, the key of an app or site, or 'span:12' or 'test:12' for a page
    show_at TEXT NOT NULL,      -- moved by "Remind me later"
    answer TEXT,                -- NULL while it waits
    closed_at TEXT,             -- answered, or its reason is gone
    opened_at TEXT              -- when it first opened
);
CREATE TABLE mode_fix (
    id INTEGER PRIMARY KEY,
    domain TEXT NOT NULL,
    title TEXT NOT NULL,
    near TEXT NOT NULL,         -- titles from the 10 minutes before, as the classifier reads them
    mode TEXT NOT NULL CHECK (mode IN ('study', 'work', 'relax', 'life')),
    fixed_at TEXT NOT NULL,
    test INTEGER NOT NULL DEFAULT 0, -- 1: about the day's random page, kept out of training (L-4)
    UNIQUE (domain, title)      -- the newest fix wins
);
```

A change to the built-in lists needs its own numbered step, which removes the `day_total` rows of the days it touches; step 5 does this for the lists of step 3.1.

**Which finished days are counted again:**

- **A new answer about an app or site:** all of them, as in Study Pet.
- **A fix, or one taken back:** only the days on which that page was open, past ones too.
- **A model file that appears, changes or goes, and step 7 itself:** none.

**When a site becomes Private,** its pages and their fixes are deleted, and its lines go from `near` of the other fixes. An app that becomes Private is only "Private" there. `PRAGMA secure_delete` overwrites what is deleted from then on. Not cleaned: the copies from before an update (`pet.db.v3` and so on) and from before the import (`pet.db.before-import`), and what an older version had deleted in the same file.

**Moving the history** (`import.rs`, started only by the click in Settings):

1. Refuse, in words, if it was done before, if the file is missing, or if any program has it open. macOS is asked which programs do (`proc_listpidspath`), so a Study Pet started in any way is found.
2. Copy Study Pet's file, with the journal that a forced kill may have left, to `pet.db.import` beside `pet.db`. If the files changed meanwhile, refuse. Only the copy is opened, so SQLite repairs the copy and never writes in Study Pet's folder.
3. Check the copy: whole, version 0 to 3, and no table or column missing that its version has. Then run the same numbered steps on it as on any older file, and read the times (below). A row with another time is deleted from the copy and counted.
4. Copy `pet.db` to `pet.db.before-import`, then join the two in one transaction. The setting `study_pet`, with the date and the numbers, is written in the same transaction and refuses a second time. A crash at any moment leaves the old state or the new one. The copy of Study Pet's file is deleted at the end, or at the next start.

Steps 1 to 3 run beside the app. In step 4 the app's own notes wait: about a second for two years and 430,000 rows.

| Data | Where both have something |
| --- | --- |
| Time: apps, pages, sound | Pet Agent's rows stay as they are. Study Pet's are cut where Pet Agent has the same kind of row; a page also where Pet Agent has "Private". They get numbers below 0, because the newest row must stay Pet Agent's |
| Private | What is Private in either, and the built-in list, comes in as "Private" without a name, and pages on such sites not at all. Pet Agent's other answer wins. A site or app that only Study Pet calls Private becomes Private in Pet Agent's history too |
| Answers about apps and sites | Pet Agent's stays. Study Pet's fills what has none. What was asked and not answered is not asked again |
| Answers for mixed sites (built-in, or `mixed` in the model file) | "Private" comes in. Any other stays out. Its mode goes into `guess` of Study Pet's pages on that site, with `sure` and `least` empty, before the two are joined |
| Page fixes, guesses, cards | Pet Agent's stay. Other pages that come in have no guess |
| Tasks from a feed | The same source and number is one task, with Pet Agent's title, time and page |
| Typed tasks | One task if title, course and due time are the same; without a due time only if both are still to do. Each row is matched once. One deleted in Pet Agent before the import is kept hidden until then, so it stays deleted (`remove_task` in `tasks.rs`). One deleted in Study Pet left no trace there, so Pet Agent's stays |
| A task in both | Done or deleted in either is done or deleted, as far as the line above allows. Estimate, planned day and reminder are filled if Pet Agent has none |
| A new task that is overdue | `reminded_at` is the time of the import, so "Did you submit it?" is not asked |
| "Right now I'm ..." | Pet Agent's stays. Study Pet's counts outside of it, and where Pet Agent noted something only for the time that Study Pet noted too. One left on ends with the last thing noted |
| Old timer sessions | All come in, with their task if it is there |
| Settings | Daily minutes, voice, block, break and sounds only where Pet Agent has none stored. Hidden courses of both. Counting by itself starts at the earlier of the two days |
| Saved day totals | Study Pet's come in. Removed, so counted again: days on which both noted something, days with an app or site whose answer differs, with a page that has a fix, or with a site whose built-in label changed |
| Streak and freezes | Not stored in either app: counted from the totals, with the same code |
| Feeds, Google, events, look-away, break | Not carried over |

**What an empty `sure` beside a `guess` means:** not the classifier but the user decided: with the model file's own list, or with an old answer in Study Pet (numbers below 0). It counts as sure for the day and the keeper. No card asks about it, and the random test page (L-4) is never one. "Pages today" calls it a guess only where it came from the model file's list.

**Every form Study Pet wrote,** from its whole git history, `4b044e7` (October 3, 2026) to `c2768c5`:

| Column | Forms, and the commits that wrote them | Import |
| --- | --- | --- |
| `session` times | "…+00:00", chrono's `to_rfc3339`, from `4b044e7` until the timer went in `8a4bce7`. An empty end is allowed and was never written | Taken, stored with "Z" |
| `session.label`, `task_id` | Since versions 1 and 2; empty before, or when the task is gone | Taken |
| `app_span`, `activity_span`, `audio_span` times | "…Z", since `c0a98c7`, `223797c`, `c1daee9` | Taken |
| `mode_declaration` times | "…Z", since `6d1b4a6`; an empty end while in force | Taken; ended as the table above says |
| `app_rule` | Key in lower case; study, work, relax, private, or empty for "asked"; `asked_at` "…Z" or empty. Since `6d1b4a6` | Taken, but for mixed sites |
| `task.due_at`, `due_date` | "…Z", or a day; never both. Python until `554bed9`, Rust since `aa9bb1b`, the same form | Taken as they are |
| `task`: `done_at`, `created_at`, `reminded_at`, `hidden_at` | "…Z" or empty; `hidden_at` since version 3 (`485eec3`), `reminded_at` filled since `c90c6af`. `planned_for` was never written | Taken as they are |
| `task_source_link` times | "…Z"; `removed_at` empty while in the feed | Taken as they are |
| `day_total` | A day and whole seconds, since `64a3bc9` | Taken, or counted again |
| `setting` | The daily minutes as a number with a fraction (`40.0`); `auto_since` a day; all others text | Those in the table above |
| `preset`, `calendar_event`, `feed_*` settings | Since `4b044e7` and `e1dcfdf` | Not taken: no timer here, and events come with the next sync |
| Tables of an older file | 1: `session`, `setting`. 2: with tasks. 3: from `485eec3` on, and five commits added tables without a new number | The missing ones are made, empty |

**Secrets:** feed addresses and the Google token are in the Keychain under `com.hiennguyen.petagent`. The database is not encrypted.

## When things fail

| What fails | What the user sees | What happens |
| --- | --- | --- |
| The app crashes | The pet is back in about 10 s | launchd restarts it; waiting cards are in the database |
| It crashes at every start | The icon shows trouble | Starts with fewer parts after 3 tries |
| A download fails or hangs | That source's error and last good sync | The fetcher is ended and run once more; after that the next sync tries again |
| Chrome or the extension is closed | Apps are still noted, pages are not | The extension tries again every 30 s |
| No Accessibility permission | Settings explains it | Password fields outside Chrome are not detected |
| No model file, or one that is damaged, too big or of another version | More time is "unknown"; Settings says why | The rules decide alone |
| The notch window breaks after a macOS update | The icon still opens the app | Only `notch.rs` needs fixing |
| A database upgrade fails | The app says so and stops upgrading | The transaction is undone; a copy is made before each upgrade |

## Security

- **Feeds and page titles are untrusted text.** Windows show them as text, never as HTML, and the content security policy allows only the app's own files and its own commands: no inline script or style, no `data:` picture, no form that leads elsewhere. It is in both `tauri*.conf.json`. Tauri adds it only to built pages, so `vite.config.ts` sends the same one in dev, plus Vite's own socket; pictures always stay files (`assetsInlineLimit`).
- **The Chrome socket** can be opened only by the same user. Another program running as that user could still send made-up pages. Accepted, as in Study Pet.
- **Only the fetcher has network code.** The core must not gain an HTTP client.
- **Errors and logs** never include feed addresses, tokens or page titles.

## How it is tested

| What | How |
| --- | --- |
| Rules, cards included | Unit tests beside the code, with a made-up clock |
| Database steps | Upgrade a version 3 file with made-up rows, and compare the rows after |
| Fetcher | Study Pet's sample feeds and its process test |
| Classifier | Unit tests with a small made-up model. Same answers as Python on the labeled visits; run locally, since the labels are private |
| The hours of the timeline | `npm test`: one minute, a full day, past midnight, both clock changes |
| Where the pet's windows go, and what it shows | Unit tests with made-up screens, in `notch.rs` and `rules/pet.rs` |
| Notch: keyboard, Spaces, full screen | By hand, with the step 0 list. The screen-control tool could not click an app like this |
| Staying on | By hand: restart, forced kill, a night asleep, Quit |
| Moving the history | Unit tests for each rule, each kind of broken file and random pairs of made-up histories |
| CPU and memory | Measured over a full day (A-12), with `tools/measure_day.py` |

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
| 4 | A fix matches the exact title. Titles with a changing number, such as "(3) Inbox", will not match again | **Decided:** a counter in front is ignored when a fix is looked up; see "The classifier" |

**To check early**

| Question | In step |
| --- | --- |
| Does the Accessibility permission hold when launchd starts the app? | 2 |
| ~~Does a double-click start a second copy, or does macOS only wake the running one?~~ It only wakes the running one (Tauri's `Reopen`). Both show the window | 2, done |
| ~~How can the app tell that another app is in full screen?~~ `currentSystemPresentationOptions`; see "A card". To be seen with a real full-screen app | 3, built |
| Where does a Canvas feed's address lead? In Study Pet's sample feed it is a calendar page, not the assignment itself, so the fetcher builds the assignment's address from the course and assignment numbers. Check one against the real feed | 3 |

## Decided on Dec 31, 2026

- Moving the history keeps Pet Agent's page fixes and replaces its other test data.
- The classifier's guess is saved with each page, so old days never change.
- The author's trained classifier is the only model, so the agent is dropped.
- LinkedIn is Life. Only old days that conflict with the new rules are counted again.
