# Pet Agent: Product Spec

Dec 31, 2026 · draft 5 · based on Study Pet 0.2.0 (`~/Pet`, commit `c2768c5`, all Rust) · looks and sizes are in `design.md` · how it is built is in `architecture.md` · progress is in `build.md`, problems in `issues.md`

## Overview

Pet Agent is the next version of Study Pet. It does everything Study Pet does today, and adds two things first: open it once and it stays on, and it lives in the MacBook's notch instead of on top of your windows. It comes back after a restart or a crash, and stops only when the user says so.

**Goals**

- Open once, on from then on.
- Keep the user focused, and make sure nothing due slips by.
- Never cover something the user wants to click, except for a real drift.
- Keep every feature Study Pet has now, working the same way.
- Keep each user's data on their own computer. No page, title or task is ever sent to a model provider.
- Be open source, so anyone can run it, check it and change it.
- Keep Study Pet installed and untouched until Pet Agent has replaced it.

**Non-goals**

- No reading of the screen, keystrokes, webcam or microphone. Names and times only.
- No server of our own, and no analytics, cloud sync, accounts, multiple devices or mobile app.
- No language model, local or in the cloud: no Ollama, Claude or OpenAI. The only model is the small classifier the author trained, which picks a mode for some pages (B-2, results in `experiments.md`).
- No chat, and no questions in free wording. They need a language model.
- No write-back to Canvas or calendars.
- No knowledge graph or timelapse (dropped from Study Pet on 2026-10-11).

**How to read the status columns**

| Status | Meaning |
| --- | --- |
| Carry over | Built in Study Pet. Copy the code and keep the behavior |
| Change | Built in Study Pet, but always-on or the new identity needs it altered |
| New | Not in Study Pet; needed for the first version |
| Proposed | An idea that needs the user's decision before it is built |

Requirement IDs from Study Pet are kept (P-1, C-2, ...). New ones start with A, B (the model), L (learning) or N (the notch). B-1 and B-3 to B-11 were about the dropped agent and are not used again.

## Study Pet and Pet Agent compared

| Area | Study Pet today | Pet Agent | Status |
| --- | --- | --- | --- |
| Starting | Opened by hand each time | Opened by hand once, then at every login | New |
| After a crash | Stays closed until reopened | Restarted by macOS | New |
| Closing the app window | Hides it; the pet stays | Same | Carry over |
| Quitting | Like any app, so Cmd+Q ends it | Only "Quit" in the menu bar icon or the app menu | New |
| Presence | Pet window, plus an ordinary Dock app | The pet in the notch and a menu bar icon, no Dock icon | New |
| Questions and reminders | A bubble; answers are given in the app window | A card that drops from the notch, with buttons | New |
| A second copy | Nothing prevents one | Opens the window of the running one | New |
| Waking from sleep | Next feed sync can be 30 minutes late | Syncs on wake | Change |
| State in memory | Look-away is lost on restart | Look-away survives a restart | Change |
| Pet, modes, focus keeper, streak, tasks, recap | Built | Same | Carry over |
| Decisions | Fixed rules, no model | Same rules, plus the author's own small classifier where they are weak (B-2) | Change |
| Rules code | Rust, inside the app since Dec 25, 2026 | Same | Carry over |
| Talking to it | Clicks, and one quick-add line | Same, plus buttons on the cards | Carry over |
| Network | Task fetcher only | Same | Carry over |
| Data, Keychain, Chrome link | `com.hiennguyen.pet` | Its own, under `com.hiennguyen.petagent` | Change |

## Always on

### Requirements

| ID | Requirement | Status |
| --- | --- | --- |
| A-1 | **Open once.** The first launch explains in one sentence that the pet will stay on and start at login, then sets that up. Nothing more is needed. | New |
| A-2 | **Back at login.** The pet is visible within 3 s of login. | New |
| A-3 | **Back after a crash.** If the app ends unexpectedly, macOS starts it again within about 10 s. At most the last minute of activity is lost. | New |
| A-4 | **Quit means quit.** "Quit" in the menu bar icon, or "Quit Pet Agent" in the app menu in case macOS hides the icon, stops it until the next login or the next time it is opened. It is never restarted against the user's wish. | New |
| A-5 | **Off switch.** "Stay on all the time" in Settings, on by default. Turning it off removes the login item and leaves an ordinary app. | New |
| A-6 | **Hard to close by accident.** Cmd+Q and closing the app window only hide it, and the app used before gets the keyboard back. "Quit Pet Agent" has no shortcut. Cmd+Q needs the app's own menu item, because Tauri's ready-made Quit item ends the app and cannot be stopped. | New |
| A-7 | **One copy.** Opening the app again shows the window of the one already running. | New |
| A-8 | **Menu bar icon.** Shows whether the pet is watching, idle, looking away or in trouble. Its menu has Open app, Hide or show pet, Look away for 15 minutes, and Quit. | New |
| A-9 | **Wake.** After sleep the pet syncs its feeds and refreshes Today at once. Time asleep is never counted as activity. | Change |
| A-10 | **Look-away survives a restart.** Its end time is stored, so a crash can never make the pet start watching early. | Change |
| A-11 | **Parts recover alone.** If the task fetcher's process fails, it is started again. If it keeps failing, the menu bar icon says so and the rest of the app carries on. | Change |
| A-12 | **Light enough to forget.** The limits under "Non-functional requirements" are measured over a full day before Pet Agent replaces Study Pet. | New |

### How it works on macOS

A small settings file in `~/Library/LaunchAgents` asks macOS to run the app. This is a per-user LaunchAgent; it needs no administrator password.

| Setting | Value | Why |
| --- | --- | --- |
| `RunAtLoad` | true | Starts at login (A-2) |
| `KeepAlive` → `SuccessfulExit` | false | Restarts after a crash, but not after a normal Quit (A-3, A-4) |
| `ProgramArguments` | the app's binary and `--resident` | Lets the app tell a macOS start from a user's double-click |

**A double-click** does not become the running copy. It checks that the file is in place, asks macOS to start the resident copy if none is running, shows the app window, and exits. Otherwise two copies would run after the first launch, and the one the user opened would not be restarted after a crash.

**Why not Tauri's autostart plugin:** its documentation covers starting at login only, with no option to restart after a crash. Tauri's single-instance plugin covers A-7.

**To check early:** that the Accessibility permission works when macOS starts the app, rather than the user.

## Features carried over

All of these are built in Study Pet. Unless marked Change, the behavior stays exactly the same.

### The pet and the notch

The pet sits in the notch, beside the camera. Its states are Idle, Watching, Relaxing, Headphones, Nudging and Happy.

| ID | Requirement | Status |
| --- | --- | --- |
| P-1 | The pet is on every macOS Space. `Option+Shift+P` hides or shows it. It is no longer dragged around. | Change |
| P-2 | Eyes are open only while the focus keeper is on and the pet is watching. | Carry over |
| P-3 | A click on the resting notch opens the app on the current Space. If a card is waiting, the click brings the card back first. | Change |
| P-4 | The user can type quick commands, such as "I'm relaxing". No chat in the first version; buttons cover it. | Proposed |
| N-1 | **In the notch.** At rest it adds a small strip on each side of the camera: the pet on the left, a ring on the right that fills toward the daily goal. On a screen without a notch, the same black shape sits at the top center. | New |
| N-2 | **Never takes the keyboard.** Clicking a card does not make Pet Agent the app in front. Only the black shape catches clicks; everything around it works as if the pet were not there. | New |
| N-3 | **Stays until answered.** An open card shrinks into the notch after 15 s, with a count of what is waiting. It is still there after a restart. A card whose reason has gone, such as a finished task, removes itself; an unanswered page label goes after the end of the next day. | New |
| N-4 | **One card at a time, a few a day.** Order: drift, due soon, tasks left, page label. While the keeper is on, only drift and due-soon cards open; the rest wait. At most 3 page-label cards a day. | New |
| N-5 | **It prepares, the user confirms.** A button may open a page or set a reminder. Nothing happens without a click. | New |
| N-6 | **Usable by everyone.** Every button works with VoiceOver and is also in the app. With Reduce Motion on, cards fade instead of moving. | New |

**The cards**

| Card | When | Buttons |
| --- | --- | --- |
| Tasks left | Once when the day's first activity is noted, and once at 8 PM, if something is due that day or overdue and not done. Overdue tasks are marked | Start (opens the task's page, or the task in the app if it has none), Remind me at 8 PM |
| Due soon | When the time left is close to the estimate, once a day per task (as in Study Pet) | Start, Remind me later |
| "Did you submit it?" | Once after a Canvas task's due time | Yes, Not yet |
| Page label | The classifier is unsure about a page that has been in front for 3 minutes | Work, Study, Relax, Life, with the best guess outlined |
| Drift | See "Focus keeper" | Back to the task, I'm on a break |
| Welcome back | The user returns from a drift; goes by itself | None |

**Answers to a drift card** (decided on Jan 1, 2027):

- **Back to the task:** if the user is still drifting 2 minutes later, the pet speaks again, however often the button was used. Before 5 minutes of drift it speaks from the notch, from then on in the middle.
- **I'm on a break:** no nudge and no site block until the user is back in Study or Work by themselves. There is no time limit.

### Activity modes

Every stretch of time is Study, Work, Relax, Life or Private, judged by the app or site in front.

- **Life** is new. It covers errands such as banking, travel, housing and meals; `labeling.md` has the full rules. It is neutral: it earns no streak time, never counts as drift, and does not turn the focus keeper on or off. A run of Study or Work waits while Life is in front: it neither grows nor ends, and the break suggestion moves back by as much. Like anything that is not drift, Life ends "Relax in a row". While the user says "I'm running errands", nothing is drift. An errand under 3 minutes keeps the label around it, as any detour does.

- **Signals, strongest first:** the user's declaration ("Right now I'm..."), a fix for that page (L-1), a learned answer, the built-in category list, then the classifier on mixed sites and sites without a rule (B-2). The Private gate comes before all of them.
- **Built-in lists follow `labeling.md`.** Where Study Pet's lists differ, the new rule wins: LinkedIn is Life, not Work. Mixed sites skip the built-in list and go to the classifier; without a model file they are "unknown", and the pet does not ask about the whole site. The author's own sites, such as a campus housing page, are never in the code: they come with the private model file.
- **Smoothing:** a label changes only after about 3 minutes. Unknown time takes the label it follows.
- **Reddit** is mixed, but mostly a feed. So that it is no way around the keeper, every page of it is drift and a stay of 3 minutes or more is "unknown", never Study or Work, until an answer, a fix or the classifier says what the page is. For the 3 minutes it counts as a Relax site: Reddit and TikTok in short turns are one stretch, never Study or Work.
- **Unknown apps and sites:** asked about once, after 3 minutes in front that day; the answer is remembered. Until then their time is "unknown". The pet asks only when the classifier is unsure. On a mixed site the card asks about that page, not the whole site, and the answer is kept as a fix (L-1). Until it is answered, the time stays "unknown".
- **Declarations** end at midnight or when changed.
- **Music apps and sites** never change the mode. Left in front for over 60 s while the keeper is on, they count as drift. The pet wears headphones while any sound plays.

### Learning from fixes

The classifier is a finished file and does not change while the app runs. The app learns around it: a fix works at once on that page, and retraining spreads it to similar pages.

| ID | Requirement | Status |
| --- | --- | --- |
| L-1 | **One-click fix.** The Day view and the page-label card let the user pick Study, Work, Relax or Life. The current stretch changes at once, without the 3-minute wait. The same page (same site and title, whatever counter such as "(3)" stands in front) gets that mode from then on; the newest fix wins. If the title changes to another one, the time before the change keeps the fix, and the new title is a new page. A click counts only for the page that was shown: if its title has changed since, nothing is saved, and the window shows the new one and says so. | New |
| L-2 | **Fixes are kept as labels.** Each fix on an allowed page is stored with what the classifier reads: the site, the title and the titles from the 10 minutes before. Nothing Private is stored. Settings lists the fixes under "What the pet has learned", and each can be deleted. | New |
| L-3 | **Only the user's word counts.** The classifier's own guesses are never used as labels, and a guess left unfixed is not taken as right. | New |
| L-4 | **Weekly retraining.** Uses the hand labels plus the fixes, with newer labels counting more. Some of the user's answers are kept out of training as a test. A page whose test question waits is not under "Pages today", where its guess would show. Accepted: a few test answers still come after the guess was seen, because the page was labeled before and then forgotten, was labeled under another counter, or had a card with the guess the day before. The new file replaces the old one only if it does at least as well on that test, and the old one is kept as a backup. It is run by hand at first, on the user's computer. | New |

### What the pet notes

| ID | Requirement | Status |
| --- | --- | --- |
| C-1 | Every 5 s, the front app's name; for an allowed page in Chrome, its address and title. Window titles are not read. | Carry over |
| C-2 | The privacy gate runs first. Private apps, sites and windows are stored as time only, with no name. | Carry over |
| C-3 | An unknown app or site is noted by name and time, and asked about once. | Carry over |
| C-4 | Noting stops while the pet looks away, and after 5 minutes with nobody at the keyboard, unless Chrome is in front playing sound. | Carry over |

### Focus keeper

- **On** by itself after 5 minutes of Study or Work.
- **Off** after 15 minutes of Relax in a row (a page that may be Relax counts, see below), after 5 minutes away, or when the user says they are relaxing.
- **A guess may nudge only when it is very sure** (decided on Jan 1, 2027). From 60% a guess labels the day (B-2), but a page guessed Relax counts as drift only from 85%. Between the two it may be Relax, and **the ladder stands still on it:** no nudge, no step and no "Welcome back!". When the drift goes on, so does the ladder, where it was. Its time counts toward the 15 minutes of "Relax in a row" that turn the keeper off, but not toward the steps. It never turns the keeper on, and the day still counts it as Relax. A really unknown page, below 60%, ends the drift and the row, like anything that is not drift. A fix, an answer and the author's own site lists are not guesses and need no 85%. Reddit stays drift by its own rule unless an answer, a fix or a guess of at least 60% says that the page is something else.
- **Drift** is a Relax app or site, YouTube's home page, feeds or Shorts, Reddit (see "Activity modes"), or a music app past its 60 s.

| Step | After | What the pet does |
| --- | --- | --- |
| 1 | 30 s | Glances, in the notch |
| 2 | 2 min | A small card from the notch with the time and the site |
| 3 | 5 min | Jumps to the middle of the screen with its card. It goes home when the user switches back, or after 1 minute |
| 4 | 10 min, opt-in | Blocks the site in Chrome for 5 minutes |

- **Voices:** Gentle, Sassy or Roast. Lines never comment on the user's worth, intelligence or appearance.
- **"I'm on a break"** holds nudges back until the user is back in Study or Work (see "Answers to a drift card"). It does not change the mode, so the time is still noted as what it was.
- **Coming back** is always celebrated.
- **S-9:** suggests a break once per run, after 50 minutes by default (0 for never), with a sound that can be turned off.

After a crash the keeper starts from off and needs 5 minutes of Study or Work again. That is accepted.

### Streak

- A day counts at 25 minutes of Study and Work; the threshold is adjustable.
- Two freezes a month. Milestones at 7, 30 and 100 days put stars on the pet.
- The app's Day view shows the streak, and the ring in the notch shows the progress toward it.

### Tasks, imports and reminders

- **Quick add:** "MATH 101 HW3 Fri 2h" becomes a title, course, due date and estimate.
- **Views:** Today and All, with the day's calendar events above the tasks.
- **Sources, read-only:** Canvas by calendar feed; Google Calendar by sign-in, secret address or an uploaded .ics file.
- **Sync:** at launch, every half hour, on "Sync now", and on wake (A-9). A re-sync never undoes a checked task. Items gone from the source are flagged, not removed.
- **Merging:** the pet suggests merging a typed task with its imported copy; the user confirms.
- **A task's page:** a Canvas feed gives a calendar address, not the assignment. When the course and assignment numbers are both in the feed, the app builds the assignment's own address from them; otherwise it keeps the feed's address. Only `https` addresses are kept and opened, without a user name or password in them and up to 2,000 characters long.
- **Courses** can be hidden.
- **Reminders** compare the time left with the estimate, once a day per task. They also open while the keeper is on (N-4).
- **"Did you submit it?"** is asked once after a Canvas task's due time.

### The app

One window with four views: Day, Tasks, Wrap up and Settings. Day shows the whole day at a glance: study and work time, the time in each mode, a timeline, apps and sites, the streak, what is left to do, and pages to label.

It is black, to match the notch. **Maybe later, not now:** a light version, or following the Mac's light or dark setting. A light version of the Day view is already drawn (see `design.md`).

### Wrap up

| ID | Requirement | Status |
| --- | --- | --- |
| R-1 | Heatmap of the last 18 weeks: blue for more Study, orange for more Work, darker or brighter with more hours. | Carry over |
| R-2 | A click on any day shows that day's recap. | Carry over |
| R-3 | One bar of Study, Work, Relax, Life, Private and unknown time. | Change |
| R-4 | One total per app and site, longest first, with no time counted twice. | Carry over |
| R-5 | Sites are shown by name, never by address. | Carry over |
| R-6 | "What the pet has learned" folds shut in Settings and shows its count. | Carry over |

## The model

Pet Agent uses one model: the classifier the author trained in `training/`. It reads a page's site, its title and the titles from the 10 minutes before, and answers Study, Work, Relax or Life. On 100 random visits, by itself on the sites where rules are weak and with the rules elsewhere, it answered 93 and was right on 85 of those (`experiments.md`, experiment 7).

It only labels pages. It cannot hold a conversation, write text or plan, and nothing in the app depends on a model that can.

| ID | Requirement | Status |
| --- | --- | --- |
| B-2 | **Rules stay in charge.** The privacy gate, focus keeper and streak never ask a model. Modes may ask the classifier, only for allowed pages on mixed sites (such as Google Search) or sites without a rule, and only when it is at least 60% sure; otherwise the time is "unknown". It runs inside the app, and what it reads never leaves the computer. | New |

### Ideas for extra features

None is committed, and none needs a model. Each is a small addition once always-on works.

| Idea | Note |
| --- | --- |
| Morning brief: today's classes, what is due, what to start with | Always-on makes it possible: the pet is there at login |
| Evening wrap-up line in a card | Uses the recap |
| A fixed few quick commands (P-4) | Matched by rules, like quick add |

## Privacy and security

| ID | Requirement | Status |
| --- | --- | --- |
| PR-1 | The gate runs before anything is stored. A Private window is never named. | Carry over |
| PR-2 | The Chrome extension asks once per site and remembers. | Carry over |
| PR-3 | Open eyes mean watching. `Option+Shift+L` makes the pet look away for 15 minutes. | Carry over |
| PR-4 | Tokens and feed addresses are in the Keychain. The database is not encrypted. | Carry over |
| PR-6 | Only the task fetcher uses the internet. | Carry over |
| PR-9 | Each source shows its last sync and a disconnect button. | Carry over |
| PR-10 | Settings explains each macOS permission before asking for it. | Carry over |
| PR-11 | Sound is logged as on or off, never what played. | Carry over |
| PR-12 | Everything is stored on the user's computer. The project runs no server and collects no analytics or crash reports. | New |

**Private by default:** password managers, chat and mail apps, incognito windows in Chrome, any focused password field, and anything the user marks Private.

**Known holes, carried over:** private windows in browsers other than Chrome are not detected, and an unlisted app is named before the user is asked about it. An update keeps a copy of the older data, `pet.db.v6` for example, and so does bringing in Study Pet's history (`pet.db.before-import`). What becomes Private later stays in those copies, until the user deletes the files.

**What always-on changes:** the pet now records from login without being opened that day. The menu bar icon (A-8), the stored look-away (A-10) and a real Quit (A-4) are therefore part of the first version, not extras.

## Architecture

The shape is Study Pet's, with always-on, the notch and the classifier added.

```mermaid
flowchart TD
    LD["macOS launchd<br/>starts at login, restarts after a crash"]:::new --> CORE
    subgraph APP["Pet Agent app"]
        NOTCH["Notch window<br/>TypeScript"]:::new
        UI["App window<br/>TypeScript"]
        MB["Menu bar icon"]:::new
        CORE["Rust core<br/>windows, monitor, privacy gate, loops"]
        CARDS["Cards, Rust<br/>which one, when"]:::new
        RULES["Rules, Rust<br/>modes, keeper, streak, quick add"]
        CLS["Classifier"]:::new
        DB[("SQLite")]
        NOTCH <--> CORE
        UI <--> CORE
        MB <--> CORE
        CORE <--> DB
        CORE <--> RULES
        CORE <--> CARDS
        CORE <--> CLS
    end
    EXT["Chrome extension"] -->|allowed page in front| CORE
    CORE <-->|one run per sync| TF["Task fetcher, own process, Rust<br/>read-only network"]
    classDef new stroke-width:3px
```

Thick borders are new or changed.

| Part | Built with | It never | Status |
| --- | --- | --- | --- |
| Notch and app windows (`src/`) | Tauri 2, plain TypeScript, Vite | Keeps state of its own | Change |
| Notch window behavior | A macOS panel set up through `tauri-nspanel`, with `.focused(false)` on its web view (both proven in step 0) | Takes the keyboard, or catches clicks outside its black shape | New |
| Cards (module in the Rust core) | Rust, plain functions like the rules | Draws anything, or opens two cards at once | New |
| Rust core (`src-tauri/src/`) | Rust, `rusqlite` | Mixes rule logic into its window or database code | Carry over |
| Staying on, menu bar icon | launchd, Tauri tray icon, single-instance plugin | Restarts after the user quits | New |
| Rules (`src-tauri/src/rules/`) | Rust | Touches the network, the database or the clock; everything it needs is passed in | Carry over |
| Classifier (module in the Rust core) | Plain weights exported by `training/`; the ONNX file only checks its answers | Changes its own file, or decides on a clear site | New |
| Task fetcher (`fetcher.rs`, `ics.rs`) | Rust, the same program run with `--fetch` | Touches the database or writes to a source | Carry over |
| Chrome extension (`extension/`) | Manifest V3, native messaging | Keeps what it sends | Change: own ID and host name |

**Where new work goes:** watching, storing and deciding in Rust, drawing in the windows. Rules stay in their own modules as plain functions, so they can be tested without the app.

### Data

One local SQLite database with Study Pet's tables, so its history can be imported.

| Table | Holds | Status |
| --- | --- | --- |
| `app_span`, `audio_span` | Front app, sound on or off | Carry over |
| `activity_span` | Allowed pages. Also the classifier's guess and how sure it was, so a retrained model never changes past days | Change |
| `mode_declaration`, `app_rule` | What the user said they were doing; answers about apps and sites. Both must learn to accept Life | Change |
| `mode_fix` | The user's fixes to a page's mode, with what the classifier reads (L-2) | New |
| `card` | Cards waiting or answered: the kind, what it is about, when to show it, and the answer (N-3) | New |
| `day_total` | Study and Work seconds per finished day | Carry over |
| `task`, `task_source_link`, `calendar_event` | Tasks, where they came from, events. A task gets a page address, which Study Pet does not keep; without it "Start" has nothing to open | Change |
| `setting` | Settings and sync status; now also when look-away ends (A-10) | Change |
| `session` | Focus blocks from before 2026-10-13; needed for the old streak and heatmap | Carry over |
| `preset` | Unused since 2026-10-13 | Drop |

## Living beside Study Pet

Pet Agent starts as a copy of Study Pet's code in `~/PetAgent`, with its own identity. No code is shared, so work on Pet Agent can never break the everyday app.

| Shared thing | What would go wrong | What to do |
| --- | --- | --- |
| App identifier | Same data folder, Keychain entries and permissions | Use `com.hiennguyen.petagent`, and `.dev` for the dev build |
| Chrome extension | It talks to one app only, Study Pet first | Pet Agent's copy gets its own ID and host name. It asks about each site again |
| `Option+Shift+P` and `L` | Only one app may get the keys | Quit Study Pet while testing; keep the same keys |
| Two pets watching | Double nudges and reminders | Never run both day to day |
| Feeds and Google sign-in | Stored per app | Connect them once more in Pet Agent |

**Moving the history:** "Bring in Study Pet's history" in Settings does it once, after a question, and shows the days, tasks and answers it found. Nothing of Study Pet is looked at before that click. Study Pet must be closed; its files are only read. After that the two histories are separate.

- **Both histories stay.** Nothing Pet Agent noted is replaced, and a minute that both apps noted counts once, as Pet Agent has it. What the user chose in Pet Agent wins where the two differ. The rules for each kind of data are in `architecture.md`, "Moving the history".
- **Old days and the new rules:** counted again are only days with a site whose built-in label changed, such as LinkedIn, days with an app or site that has another answer now, and days on which both apps noted something. All other days keep their saved totals, and with them the streak. An old day's study and work time can go down or up.
- **Private stays Private:** what is Private in either app comes in as time without a name, unless Pet Agent has another answer for it.
- **Old answers for mixed sites** (decided on Jan 1, 2027): Study Pet's answer for a mixed site, such as GitHub or Google Docs, does not become an answer in Pet Agent, so the classifier judges each page there from now on. Two things follow. An answer "Private" always comes in. And days from before the import keep the study and work time they had: leaving an answer out is no reason to count an old day lower. Each old page on such a site keeps the mode of the old answer, also when days are counted again later; only a fix of that page changes it. Mixed are the built-in sites and those the user's model file calls mixed. The result says how many answers stayed out.
- **What cannot be read** is not guessed at. An entry whose time makes no sense stays out, and the result says how many of each kind. Only a damaged file is refused as a whole. Files of every older Study Pet version come in.
- **Old overdue tasks** from Study Pet are in Tasks and in "Tasks left", but no card asks "Did you submit it?" about one that was overdue before the import, unless its due time changes.
- **Old pages get no guess of the classifier,** because the classifier did not see them. Page fixes reach them as they reach others.
- **Not carried over:** saved feed entries, because their secrets are in Study Pet's Keychain entries. Connect the feeds once more; their tasks then meet the rows that came in.
- **Going back:** there is no undo button. Pet Agent's data from before is beside it as `pet.db.before-import`; `build.md`, "Needs the user", says how to put it back.

**Python** is needed only to train the classifier, never to run the app.

## Open source

Each user runs their own copy, with their own database and feeds. Nothing is shared with the author or with other users.

| Before publishing | Why |
| --- | --- |
| Pick a license | Without one, others have no clear right to use or change the code |
| Check the files and the git history for keys, tokens, feed addresses and databases | Anything pushed must be treated as public for good |
| Keep the author's classifier and labels out of the code, its history and the app download | `model.joblib` and `model.onnx` hold words from the author's page titles. Without a model file the app must still work: the rules decide, and the rest is "unknown" |
| Decide how others use Google Calendar | The author's Google project is in "Testing". Users need their own Google client, or the author's has to be approved. Feed addresses and .ics uploads work without either |
| Decide on Apple signing | Without a paid Apple developer account, macOS warns users who download the app. Building from source is the free route |
| Write a setup guide and a privacy page | It should say what is noted, and where it is stored |

## Non-functional requirements

| Area | Target |
| --- | --- |
| CPU | Under 5% average while studying |
| Memory | Under 300 MB for all of Pet Agent's processes, with no steady growth over 7 days. |
| Startup | Pet visible within 3 s of login |
| Crash recovery | Back within about 10 s; at most the last minute lost |
| Wrap up | Any day shown within a second |
| Internet | None except the task fetcher |

**Measured over a day (A-12)** with `python3 tools/measure_day.py`, which the user starts and which ends by itself after 24 hours. Once a minute it notes the processor time, memory and energy of all of Pet Agent's processes, the battery, and misses: someone is at the Mac, and the app runs but has noted nothing for a minute. The first look after a sleep, the lock screen and Pet Agent's own window do not count. Looking away does, because only the data would tell, and the result says so. It writes numbers only and does not open Pet Agent's data. Steady growth over 7 days needs a second run a week later, without a restart in between.

Study Pet has the same CPU and memory targets, but its docs record no measurement of them.

## Build order

| Step | What | Done when |
| --- | --- | --- |
| 0 · Notch test (**done Dec 31, 2026**) | A bare window with the black shape, two buttons and an opening animation, in a throwaway folder | Its buttons work while Chrome keeps the keyboard, clicks beside it reach what is below, and it behaves in full screen and on every Space |
| 1 · Same pet, new home | Copy the code, change the identity, drop `preset`, give the extension its own ID | Study Pet's tests pass here, and Study Pet still runs unchanged |
| 2 · Always on | A-1 to A-11 | It survives a restart, a forced kill and a night asleep, and stays closed after Quit |
| 3 · Notch and cards | The notch window (N-1, N-2), the cards (N-3 to N-6), Life in the tables, page addresses for tasks, then the black app window | Every card in `design.md` opens, waits and is answered in the real app, and none is lost in a restart |
| 3b · Classifier | Run the classifier from Rust (B-2) from plain weights, then add the one-click fix and store the labels (L-1 to L-3) | Rust and Python give the same answers on the labeled visits; a fix works at once and after a restart; the app runs without a model file |
| 4 · Take over | Import the history, measure a full day (A-12) | A week of daily use with Study Pet closed |
| 4b · Retraining | After a few weeks of fixes, make `training/` read them, compare the new model with the old one, and swap the file (L-4) | A better model replaces the old one, a worse one is refused, and the backup can be put back |
| 6 · Publish | The list under "Open source" | Someone else installs it from the guide on their own Mac |

## Success

| Metric | Target |
| --- | --- |
| Times the pet had to be opened by hand, after the first | Zero, except after Quit |
| Days with recording from login | Every day the laptop is used |
| Restarts after the user chose Quit | Zero |
| Private apps or sites named in the store | Zero |
| Data sent to a model provider | Zero |
| Days per week that count toward the streak | 5 or more |

## Open decisions

| # | Question | Suggestion |
| --- | --- | --- |
| 2 | Which extra feature comes first? | The morning brief: it needs no model and makes use of always-on |
| 3 | Does Pet Agent replace Study Pet, or do both stay? | Replace it after step 4 |
| 5 | The pet's name | Still open from Study Pet |
| 6 | Which license? | MIT, the simplest choice |
| 11 | When does the black app get a light version? | Not now. Look again after step 4 |

**Decided in step 3b, Jan 1, 2027:** the page-label card asks about one random page a day, as one of the 3 (N-4), because users fix only the mistakes they notice; it is a page of the day before, and the card shows no guess, so that the answer is a fair test for L-4. A page the user has labeled already is left out, because the guess may have been in view then; and one page never waits on two cards. A fix also changes past days on which the same page was open; a model file never does.

**Decided on Dec 31, 2026, before the build:** the author's trained classifier is the only model, which drops the plain-language agent and step 5; Study Pet's history is imported and Pet Agent's page fixes are kept; the classifier's guess is saved with each page; LinkedIn is Life, and old days are recounted only where the new rules conflict; Cmd+Q and the Canvas address get the smallest fix that works.

**Decided on Dec 31, 2026:** the pet lives in the notch; cards ask and remind, with buttons and no chat; it prepares and the user confirms; it reads only what it reads now; the pet still comes to the middle for a drift; the app is black; the app runs the model from plain weights in Rust, and the ONNX file only checks its answers; the notch and the drift pet are two windows, and the second exists only while needed; Start opens the task in the app when it has no page; in full screen, only drift and due-soon cards open.

**Decided on Dec 25, 2026** (its choices about an agent were dropped on Dec 31): the rules move to Rust; the project is open source with no server.

## Risks

| Risk | Mitigation |
| --- | --- |
| Always-on feels like surveillance | Visible icon and eyes, look-away that survives restarts, a real Quit |
| A crash at startup repeats for ever | macOS spaces restarts at least 10 s apart by default; after repeated failures the app should start without the failing part and say so (A-11) |
| Battery drain is noticed only after weeks | Measure a full day before it takes over (A-12) |
| The Google sign-in expires weekly while its Cloud project is in "Testing" | The pet says when to sign in again; moving the project to "In production" is the lasting fix |
| The notch window takes the keyboard or blocks clicks | Test it first, on its own (step 0) |
| A macOS update changes how windows near the notch behave | The window code stays in one small file, and the menu bar icon still opens the app without it |
| Cards become noise | One at a time, a daily limit, and only urgent ones while the user is focused (N-4) |
| Retraining makes the classifier worse | Only the user's word counts as a label (L-3); a new file must do at least as well as the old one, which is kept (L-4) |
