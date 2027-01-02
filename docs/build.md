# Build log

Where the build stands. Read this first, then `spec.md` (what), `architecture.md` (how), `design.md` (looks) and `issues.md` (known problems).

## Rules for everyone working here

1. **Never change `~/Pet`, `/Applications/Study Pet.app` or Study Pet's data, Keychain entries or Chrome host.** It is the user's everyday app. Reading `~/Pet`'s code is fine.
2. **Identity:** `com.hiennguyen.petagent`, and `com.hiennguyen.petagent.dev` for the dev build.
3. **One feature at a time.** Build, test, log it here, then start the next. Whoever tests a feature did not build it.
4. **A failure goes in `issues.md`** with how to see it again. It is closed only after someone other than the fixer has tested it.
5. **Smallest change that works.** Follow the code already here. No new dependency without a reason written below.
6. **Private data stays out of code, tests, logs and docs:** nothing from `data/`, the user's school, housing, bank or other personal sites, real page titles, feed addresses or tokens. Tests use made-up data.
7. **Never use `screencapture`, or anything else that makes macOS ask the user for a permission.** Do not install a LaunchAgent, open the user's apps or take over the screen** as part of an automatic test. Those checks are listed for the user.
8. **Only the lead edits the status table and commits.** Others add to the log and to `issues.md`.
9. **One `cargo` command at a time.** The Mac has 8 GB of memory.
10. **Commits and pull requests name only `victornguyen7`.** No Claude or Claude Code as author or co-author, and no "Generated with" line.

## Status

| Step | Feature | State |
| --- | --- | --- |
| 0 | Notch test | Done, tested by the user |
| 1 | Study Pet's code moved here, new identity | Done, tested by a second agent |
| 2a | Menu bar icon, no Dock icon, Quit and Cmd+Q; issues 7 to 11 | Done, tested by other agents; hand checks wait for the user |
| 2b | Login item, restart after a crash, one copy, off switch | Done, tested by a second agent; install waits for 2c and issues 17 and 19 |
| 2c | Wake, stored look-away, parts recover alone; issues 17 to 19 | Done, tested by a second agent; install and hand checks wait for the user |
| 3.1 | Life mode, new site lists, tables for cards, task addresses; issues 22 to 26 | Done, tested by a second agent, fixes retested by a third |
| 3.2 | Tauri update, the notch strip and the drift pet | Done, tested by a second agent, fixes retested by a third; hand checks wait for the user |
| 3.3 | The cards | Done, tested by a second agent, fixes retested by a third; hand checks wait for the user |
| 3.4 | The black app window; issues 41 to 44 | Done, tested by a second agent; hand checks wait for the user |
| 3b | Classifier and fixes; issues 45 to 52 | Done, tested by a second agent, fixes retested by a third; issues 53 to 55 in progress, then a new app for the user |
| 4 | Move the history, measure a day | Not started |
| 4b | Retraining from fixes | Waits for a few weeks of fixes |
| 5 | Agent | Dropped: the user's own classifier is the only model |
| 6 | Publish | Not started |

## Commands

Run these in `/Users/hiennguyen/PetAgent`. Only one cargo command at a time: the Mac has 8 GB of memory.

```bash
npm ci                                  # once, and after package-lock.json changes
npm run build                           # type check, and bundle the windows
npm test                                # the hours of the timeline
(cd src-tauri && cargo build)
(cd src-tauri && cargo test -- --ignored same_answers --nocapture)   # the classifier answers as Python does; needs data/, after training/export_json.py
(cd src-tauri && cargo test)            # some tests use the real Keychain, under com.hiennguyen.petagent.test*
npm run tauri dev                       # starts the dev app, "Pet Agent Dev", with pet.db in this folder
npm run tauri build -- --bundles app --config src-tauri/tauri.daily.conf.json   # the daily app, for /Applications
```

- **Ports:** Vite uses 1430 and 1431. Study Pet keeps 1420 and 1421.
- **Signing:** the daily config still signs with the "Study Pet Local Signing" certificate. It is only a name on this Mac; no new certificate was made.
- **Chrome extension:** load `extension/` unpacked. Its ID is `mcpmeeedcfnaaimdopcllibocmomoeln`, fixed by `key` in `extension/manifest.json`.
- **Database:** to change a table, add a step to the end of `STEPS` in `src-tauri/src/db.rs`. `fixtures/v3.sql` is a made-up Study Pet file to test against. An older `pet.db` is copied to `pet.db.v3` (or its version) before it is upgraded.

## Needs the user

Checks nobody else can do. Everything takes about an hour and three quarters, after a build of a few minutes: the window 15 minutes, the notch and its cards 50, staying on 25, the classifier 15. If time is short, do the eight marked **(matters most)**, about an hour. Write down any point that fails, with its number.

**Before you start**

- Quit Study Pet, and leave it closed until you are done: both apps use `Option+Shift+P` and `Option+Shift+L`, and both would note your day. Nothing here changes Study Pet or its data.
- **Quit Pet Agent** in the menu of its menu bar icon, if it is there, and wait until the icon is gone. Without this the old program goes on while its file is replaced.

**Install.** The lead first builds the tested app into `release/`, which git ignores. The lines move it out, so they work once for each build: "No such file or directory" means that it is already in Applications. macOS may ask for your password, to use the "Study Pet Local Signing" key.

```bash
cd ~/PetAgent &&
codesign --force --sign "Study Pet Local Signing" "release/Pet Agent.app" &&
rm -rf "/Applications/Pet Agent.app" &&
mv "release/Pet Agent.app" /Applications/
```

Do not open the app inside `release/`: macOS would start it from there from then on.

**The window**

1. **First look (matters most).** Open Pet Agent in Applications. The app window is now black, with Day in front, and typing works in it. The pet is no longer in a window of its own: it sits at the notch. There is no Dock icon.
   - **Over the app from step 2c** there is no first message. Your tasks, streak and answers are still there: the old data is copied to `pet.db.v4` first and then brought up to date. The older app cannot open the new file.
   - **If Pet Agent was never opened on this Mac,** one message says that it stays on and what it notes. Choose OK. macOS may say that a background item was added.
   - This prints `state = running`: `launchctl print gui/$(id -u)/com.hiennguyen.petagent | grep -m1 "state ="`
2. **Shape and sizes.** All four corners are round, without a light corner, a second line or a gray bar. The red, yellow and green buttons are in line with "Day". Dragging the black beside the views' names moves the window, and a double-click there zooms it. Make it as small as it goes, then full screen: nothing is cut off, and only the view scrolls.
3. **Hide and show.** Press Cmd+Q, and open the window again with "Open app" in the icon's menu. Do the same with Cmd+W and the red button. Each only hides it, and typing goes back to the app you used before. "Hide pet" and `Option+Shift+P` both hide and show the pet. With the window hidden, open Pet Agent in Applications again, once from another Space: the window comes to the front, and there is still one pet and one icon.
4. **Keys only.** Press Tab from "Day" on: a blue ring shows where you are, and Return presses it. In Wrap up the arrow keys go from day to day in the squares.
5. **Your own day.** Use another app for a minute, then look at Day: the app is under "Apps and sites", the timeline fits what you remember of today, and a Private app is only "Private". The slime in the menu bar is easy to read and has open eyes; its menu says "Watching".

**The notch and its cards**

6. **Look and clicks (matters most).** The slime sits left of the camera and the ring right of it, in one black shape with the notch. Nothing is cut off. Type in another app, and click just left of, right of and below the strip: that app gets each click. Click the strip: the app window opens and has the keyboard. Cmd+Q: typing goes on in the other app.
7. **A drift (matters most, 25 minutes).** It needs a task that is due later. Work in an app or site that counts as Study or Work for 5 minutes, until the eyes open. Then, typing in the search box of a Relax site all the time, so that you see whether a letter is lost:
   - Stay. After 30 seconds the pet leans over, after 2 minutes a small card opens, after 5 minutes the pet is in the middle with its card. Click just beside the slime and on it: the app below gets both clicks (issue #33). Go back to work: it goes home and says "Welcome back!".
   - Drift again, and choose "I'm on a break" on the small card with one click. Within 5 seconds the icon's menu says "On a break", and no nudge comes. "End the break" is in that menu and in Day; choose it in one, and it is gone from both.
   - Work for 5 minutes, drift again, and choose "Back to ..." on the small card, but stay: after 2 minutes the pet speaks again.
8. **Cards (matters most).** With the eyes closed (Quit and open the app, if they are open), add "Test today 20h" under Tasks, hide the window and type in another app. Within a minute a "Due soon" card opens, and no letter is lost. Leave it: after 15 to 20 seconds it is an amber dot with a number. Click the strip: the card is back. Rest the pointer on it: it stays. Choose "Remind me later" with one click: the card goes, and typing goes on.
9. **Start.** On the card of a task with a page, "Start" opens the page in the browser. For a typed task it opens the app in Tasks, with the task in the list.
10. **Full screen and questions.** First answer every waiting card, or no question opens: click the strip until it opens the app. Put an app that the pet does not know in full screen for 4 minutes, with the eyes closed. The strip is there, "Open app" and Cmd+Q work, and no card opens. Leave full screen: within a minute it asks what the app is for, and the answer is in Settings under "What the pet has learned". The strip is on every Space.
11. **Screens.** With an outside screen: plug it in, unplug it, and close the lid with it plugged in. The strip stays at the notch, or moves to the top center of the outside screen.
12. **Quiet motion.** Turn on "Reduce motion" in System Settings, Accessibility. `Option+Shift+L` twice: the line appears without growing. In a drift of 5 minutes the pet fades into the middle and out again, without jumping or rocking. Turn it off again.
13. **VoiceOver.** With a card open, it reads the title and the name of each button, and can press them. The same buttons are in the app under "Waiting for you". In Day's timeline it reads each mode with its times.

**Staying on**

14. **Forced kill (matters most).** At least 2 minutes after the start, add "Second test today 20h" under Tasks and leave its card until it is an amber dot. Choose "Look away for 15 minutes": the slime is crossed out. Run the line below, click into a text in another app and keep typing. The pet is back in about 10 seconds, no letter is lost, and the slime is still crossed out. Choose "Stop looking away": the dot is there. Delete both test tasks in the app.
    `sleep 5; pkill -9 -f "Pet Agent.app/Contents/MacOS/pet-agent --resident"`
15. **Crash loop.** Run that line again each time the pet is back, without a pause: after two or three times the icon shows trouble, and its menu says that it kept crashing. Then choose Quit and wait a minute: it stays gone. Open it: the pet is back, without trouble and without a question.
16. **Lid.** In "Wrap up", note the time of the app in front. Close the lid for 5 minutes and open it. The time has not grown by those minutes.
17. **Off switch.** In Settings turn "Stay on all the time" off. The pet stays, and `ls ~/Library/LaunchAgents | grep petagent` prints nothing. Turn it on again: the line prints the file.
18. **Log in again (matters most).** Save your work: this logs you out. In Settings, under "Permissions", choose "Ask macOS for it" and allow Pet Agent, if it does not say "allowed" yet. Then log out and in. The pet is there within about 3 seconds, without the app window, and Settings says "allowed".

**The classifier and fixes (step 3b)**

Put the model beside the daily app's data, then Quit Pet Agent and open it again, because the file is read at the start. Only you can read it. The first line is needed once for each newly trained model.

```bash
~/PetAgent/.venv/bin/python ~/PetAgent/training/export_json.py
install -m 600 ~/PetAgent/data/model.json ~/Library/"Application Support"/com.hiennguyen.petagent/model.json
```

Points 19 to 21 also need the Chrome extension: load `extension/` as described under "Commands", open a page on GitHub or Google Docs, and say yes when it asks about the site.

19. **The model (matters most).** Settings, "What the pet has learned", says "In use: your classifier from December 30, 2026". Open a page on the site you allowed, and wait a minute: in Day, under "Pages today", it has a mode with "a guess", or "Unknown".
20. **One click (matters most).** Pick another mode for the newest page: the button lights up, and the timeline and the total follow at once, without 3 minutes. Quit and open the app: it is still so. "Forget" the page in Settings: the guess is back.
21. **A question about one page.** With the eyes closed, and after every waiting card is answered, leave a page that says "Unknown" in front for 3 minutes, on a site with all kinds of pages: GitHub, Google Docs, a Google search, ChatGPT or Claude. Within a minute more a card asks "What is this page for?" with one button outlined. On a site the pet does not know, the card asks about the whole site instead. If no page is "Unknown", skip this. From the second day on, one card a day asks about a page of the day before that you have not labeled, without a guess.

**Later, in daily use**

- **Calendar.** For Google sign-in, give the daily app its own copy of the client file, which only you can read, then choose "Sign in with Google" in Settings. It needs no restart.
  `install -m 600 ~/PetAgent/google_client.json ~/Library/"Application Support"/com.hiennguyen.petagent/google_client.json`
  Then turn Wi-Fi off and choose "Sync now": Settings shows the error. Turn it on and sync again: the error is gone.
- **A task's page (from step 3.1 on).** With Canvas connected, choose "Open" beside a task: the assignment itself opens in the browser, not a calendar page.
- **Chrome pages.** With the extension from point 19, it asks about each site again.
- **A night.** Close the lid in the evening with windows open. In the morning yesterday and today show nothing for the night, and Settings shows a sync from about a minute after you opened the lid. Up to 5 minutes too much would be issue #21.
- **Idle.** After 6 minutes without touching the Mac, and no sound in Chrome, the slime is an outline with closed eyes.

**Which pet starts at login.** Pet Agent starts at every login. Run only one of the two day to day: with both, you get double nudges, and the one that started first has the shortcuts. To use Pet Agent, take Study Pet out of System Settings, General, Login Items, if it is listed there. To go back to Study Pet, turn "Stay on all the time" off, Quit Pet Agent and open Study Pet.

**To remove it all again** (this deletes what Pet Agent recorded; Study Pet is not touched), choose Quit first, then run the lines below. An error from the first one only means that it was not loaded.

```bash
launchctl bootout gui/$(id -u)/com.hiennguyen.petagent
rm -f  ~/Library/LaunchAgents/com.hiennguyen.petagent.plist
rm -rf "/Applications/Pet Agent.app" ~/Library/"Application Support"/com.hiennguyen.petagent
rm -f  ~/Library/"Application Support"/Google/Chrome/NativeMessagingHosts/com.hiennguyen.petagent.json
rm -rf ~/Library/Caches/com.hiennguyen.petagent ~/Library/WebKit/com.hiennguyen.petagent
rm -f  ~/Library/Preferences/com.hiennguyen.petagent.plist
```

The names must end in `petagent`: `com.hiennguyen.pet` is Study Pet. In Keychain Access, delete the items named `com.hiennguyen.petagent`. In System Settings, remove Pet Agent from Accessibility. In Chrome, remove the extension.

## Log

- **Dec 31, 2026 · lead:** spec updated to draft 4 with the user's decisions. This log and `issues.md` started.
- **Dec 31, 2026 · lead:** the user's trained classifier is now the only model (spec draft 5). The Ollama, Claude and OpenAI agent is dropped. Steps 1 to 4 do not change.
- **Dec 31, 2026 · builder, step 1:** Study Pet's code copied here from its commit `c2768c5`, with the new names, ports, extension key and Keychain test names. The extension's private key was never saved. `preset` is dropped in database step 4. Each step now runs in a transaction, and an older file is copied first.
  - **Decisions:** SQLite makes the copy (`VACUUM INTO`), so work left in the journal by a crash is in it. If the copy fails, nothing is upgraded. Vite no longer watches `data/`, `training/`, `.venv/` and `notch-test/`. Left out: `src_logo/` (nothing uses it) and Study Pet's docs.
  - **Checks:** `npm ci`, `npm run build` and `cargo build` pass without warnings. `cargo test`: 70 passed, 0 failed, 2 skipped (they need the internet or a desktop, as in Study Pet). Three tests are new: the extension ID, the version 3 upgrade, and a failed step. One is gone: the preset seeding.
  - **Not checked:** the app was not started, the extension not loaded, and no release build made.
- **Dec 31, 2026 · tester, step 1:** passed, with one new problem (#6). Every difference from Study Pet is explained by this step. Build and tests pass: 70 passed, 2 skipped; only the preset test is gone.
  - **Database:** made-up files of versions 0 to 3, with and without an unfinished journal, kept every row, and each copy matched its original. A failed step, a failed copy and a locked file left the data usable.
  - **Real app:** the dev app ran about 50 seconds without an error and made a version 4 file without `preset`. Everything started was stopped and its `pet.db` deleted. Study Pet's Chrome host file did not change.
  - **Not checked:** the extension in Chrome, the windows by eye, feeds and Google sign-in, running beside Study Pet (it was closed), and a release build.
- **Dec 31, 2026 · lead:** the repository is public at github.com/victornguyen7/Pet-OS. The author's own sites moved from `training/` to `data/sites.json`; training loads exactly the same visits and rules as before. Pushed after each tested feature.
- **Dec 31, 2026 · fixer, before step 2:** #3, #4, #5 and #6 fixed, waiting for a test. If `pet.db` cannot be opened, copied or upgraded, or is from a newer app, the user sees a message and the app ends with code 0. Vite is 8.4.6. `google_calendar_oauth.md` is a shorter, generic version of Study Pet's guide.
  - **Decision:** macOS draws the message (`CFUserNotificationDisplayAlert`, no new crate), not `NSAlert`. `NSAlert` would let the pet's page run behind it and call commands with no database, and a background app's alert can open behind other windows.
  - **Checks:** `npm run build` passes and `npm audit` is clean. `cargo test`: 71 passed, 0 failed, 2 skipped; one test is new. Vite answers on port 1430. With made-up files (not a database, version 5, blocked copy), the dev app gave the right text and code 0 and left the file's bytes unchanged; for this, a stand-in answered the message. The real message's window was seen in the window list.
  - **Not checked:** the message by eye, pressing its OK button, and a release build.
- **Dec 31, 2026 · tester, fixes before step 2:** #3, #4, #5 and #6 pass and are closed. New: #7 (an error later in `setup` still aborts with 134; fix it before the LaunchAgent), #8 (the message's wording) and #9 (course codes in test data).
  - **Checks:** `cargo test`: 71 passed, 0 failed, 2 skipped. `npm run build` passes, `npm audit` is clean. The dev app was started with made-up files: not a database, blocked copy, failing step, version 5 with and without unfinished work, locked, read-only, damaged, and a folder. All gave the right text and code 0, and no row was lost. With the cause gone, the blocked and the half-upgraded file opened with every row.
  - **How:** a stand-in answered the message. macOS's real one was also called twice with a 5 second limit, so it closed by itself. All `pet.db*` files made were deleted.
  - **Not checked:** the message by eye, a full disk, and a release build.
- **Dec 31, 2026 · builder, step 2a:** menu bar icon with its menu (`src-tauri/src/tray.rs`), no Dock icon, and Cmd+Q and closing a window only hide. Quit in the menu bar ends the app with code 0. #7, #8 and #9 fixed, waiting for a test.
  - **Trouble means:** the last activity sample could not be saved, the feeds cannot be read, or a connected feed fails and has had no good sync for a day (or never). The day is the rule Today already uses, so an hour offline is not trouble. Looking away is shown before trouble, and trouble before idle. Failed page or sound samples are only logged.
  - **Decisions:** the icon follows the 5 second samples and every click in its menu. Idle means no sample saved for 15 seconds, so it also shows while Pet Agent's own window is in front. Tauri's ready-made app menu stays; only its Quit item is replaced by "Hide Window". The icons are the pet's own pixels; each state has its own shape. Tauri's `tray-icon` feature was turned on; `Cargo.lock` did not change.
  - **Checks:** `cargo test`: 72 passed, 0 failed, 2 skipped; one test is new, two were extended. `npm run build` passes. The dev app ran 36 seconds without an error. With temporary test code, since removed, in the running app: the words followed each menu choice; the Cmd+Q item and Cmd+W hid the window; the Edit items, Cmd+W and Cmd+H are in the menu; the pet came back after Cmd+H; Quit and macOS's own `terminate:` (used at logout) ended with code 0. A file with a number as a feed address started, logged the error and showed trouble.
  - **Not checked:** the icon by eye, real clicks and keys, the keyboard and Spaces with "Open app", a real logout, a failing shortcut plugin, and a release build.
- **Dec 31, 2026 · tester, step 2a:** works as asked, with three new problems: #10 (the keyboard stays with Pet Agent after Cmd+Q and Cmd+W) and #11 (no Quit if macOS hides the icon), both medium, and #12 (low). #7, #8 and #9 are closed. The checks for the user were corrected.
  - **Checks:** `cargo test`: 72 passed, 0 failed, 2 skipped. `npm run build` passes. The dev app ran 30 seconds without an error, and its `pet.db` was deleted.
  - **How:** test code inside a copy of the app, with its own database and without the Keychain, Chrome's folder or `google_client.json`. It sent made-up keys to the app's own menu and called the menu bar menu's handler directly.
  - **Seen:** the words, tooltip and template icon for each state; Cmd+Q, Cmd+W and Cmd+H only hide, and "Open app" brings the window back from each and from minimized; the Edit keys are all there; Quit, Quit twice, and macOS's `terminate:` end with code 0, also during a sync. Without a menu bar icon, Cmd+Q still ends the app.
  - **Not checked:** the icon in the real menu bar, real clicks and keys, Spaces and full screen, a real logout, a failing shortcut plugin, and a release build.
- **Dec 31, 2026 · fixer, step 2a:** #10 and #11 fixed, waiting for a test. `hide_panel` in `windows.rs` is now the only way the app window is hidden, and it gives the keyboard back. The app menu has "Quit Pet Agent", without a shortcut. Tauri's own Quit is found by its text; if it is not there, nothing is removed and that is logged.
  - **Checks:** `cargo test`: 72 passed, 0 failed, 2 skipped; none is new, because this needs a desktop. `npm run build` passes.
  - **How:** test code in a copy of the app, with its own database and identity, since deleted. Without the fix Pet Agent stayed in front after all three ways of hiding. With it, the app used before was in front again each time, and the pet stayed visible or hidden as it was. Also right: a minimized window, hiding twice, hiding and opening at once, closing from behind another app, and opening after Cmd+H. "Quit Pet Agent" ended the app with code 0.
  - **Not checked:** real keys and typing, a full-screen window, other Spaces, a Mac with no other app open, the pet by eye (it may blink), and a release build.
- **Dec 31, 2026 · tester, fixes of step 2a:** #10 and #11 pass and are closed. No new problem. One check for the user was added to point 8 (Cmd+Q in full screen).
  - **Checks:** `cargo test`: 72 passed, 0 failed, 2 skipped. `npm run build` passes. No private data, secret or old course code in the uncommitted changes and new files.
  - **How:** test code in a copy of the app, as a bundle named "Pet Agent" with its own identity and database, since deleted. It sent made-up keys to the app's own menu and read which app was in front. Tauri 2.12.1 writes its menu in English whatever the Mac's language, so its Quit is found.
  - **Not checked:** real keys and typing, full screen, other Spaces, a Mac with no other app open, a hide that fails (only read in the code), the pet by eye, and a release build.
- **Dec 31, 2026 · builder, step 2b:** the LaunchAgent, the launcher, one copy, "Stay on all the time" in Settings, and the crash counter, in `src-tauri/src/launch.rs`. New crate: `tauri-plugin-single-instance` 2.5.5, which the spec names; no other crate changed version. New `src-tauri/Info.plist` with `LSUIElement`.
  - **Launcher:** it gets macOS to run the app, waits (3 s for the job, 10 s for the app), then starts like any copy. If one is running, the plugin asks that one for its window and ends this one. If none is, because macOS refused, this copy becomes the app, so a double-click never does nothing. The plugin's socket is open before the database is, so while "can't open your data" is shown the launcher ends at once.
  - **Crash counter:** `pet.db.starts` holds the count and the time of the last start. A start counts on only within 90 seconds of the one before; the third such start goes without the Chrome link and the sync. So nothing has to clear it after a healthy minute, and a kill or a restart now and then never adds up. Quit and logging out clear it. Dev builds count only with `--resident`.
  - **Keyboard:** not activating at launch was not enough, because wry activates the app for each new web view. A copy started by macOS is therefore "prohibited" until its windows are made.
  - **Decisions:** `ProcessType` is `Interactive`; without one, macOS limits processor and disk. Staying on is offered only to an app outside disk images and macOS's temporary copies; elsewhere, and in dev builds, the switch is greyed out. Turning it on takes full effect the next time the app is started. Opening a copy at another place replaces the running one.
  - **Checks:** `cargo test`: 78 passed, 0 failed, 2 skipped; 6 are new, and use a temporary folder and a made-up `launchctl`. `npm run build` passes. `npm run tauri dev` ran 45 seconds without an error.
  - **Seen with the dev program, also as a made-up app bundle:** a second copy ends with code 0 and shows the first one's window, also when asked while that one is still starting; a second `--resident` shows nothing. Opening the bundle while it runs only wakes the running copy (Tauri's "Reopen"), which shows its window in front. In 5 of 5 starts with `--resident`, the app in front stayed in front and the pet was there. Three starts with kills gave the trouble mode; a normal end removed the counter.
  - **Release bundle:** built without signing, never opened, and deleted. `Info.plist` has `LSUIElement`, and the message's text is in it.
  - **Not checked:** anything with the real `launchctl` or LaunchAgents folder, the first message by eye, the switch by clicking, signing (it could ask for the keychain password), a login, and the trouble text by eye.
- **Dec 31, 2026 · tester, step 2b:** works as asked with a stand-in for launchd; the real one is still unchecked. New: #17 (the first message does not say that activity is noted; fix it before the user installs, because it is shown only once), #18, #19 and #20 (low). #13 to #15 are rightly low. #16 is answered: it needs a newer Tauri, not only `.focused(false)`.
  - **Checks:** `cargo test`: 78 passed, 0 failed, 2 skipped. `npm run build` passes. `npm run tauri dev` ran 3 minutes without an error, and the real LaunchAgents folder did not change. No private data or secret in the diff and the new files.
  - **How:** a debug copy of the app as a bundle with its own identity, a made-up home folder, no Keychain, and a script in the place of `launchctl` and launchd. All of it was stopped.
  - **Seen:** the first start hands over in about a second. Quit ends with code 0 and nothing comes back. After a kill, a real-looking memory fault and a panic it is started again, and the app in front stayed in front. The third quick start went without the Chrome link; Quit and opening again ended that. A double-click during the wait for a restart, a moved app, a damaged file, the switch turned on and off from the page, and a launchd that refuses or is late each left one pet. After "Don't stay on" it does not ask again.
  - **Corrected above:** the removal steps left three things behind, and point 9 needs a new build.
  - **Not checked:** the real launchd, a login, a logout, the messages by eye, signing, and a release build.
- **Dec 31, 2026 · builder, step 2c:** wake (A-9, in the new `src-tauri/src/wake.rs`), stored look-away (A-10) and a second try for a failed fetcher (A-11). #17, #18 and #19 fixed, waiting for a test. No new crate. New: #21 (low).
  - **Wake:** the minute loop and the sync go on at once. A feed that cannot be reached in the first try after a wake or a start, or because the Mac slept during the download, keeps its last status and is tried again after 15 seconds. "Sync now" still shows an error at once.
  - **Time asleep:** sleeps of 15 seconds or less were counted, because samples that close are joined. Now nothing is noted in the 15 seconds after the Mac falls asleep. A gap in the samples also no longer brings the keeper's break suggestion closer; this includes gaps without sleep, such as Pet Agent's own window in front.
  - **Fetcher:** a process that fails twice shows as that source's error, and the trouble icon follows the one-day rule of step 2a. One that hangs twice holds the sync up for 4 minutes. Google sign-in is not tried twice.
  - **Checks:** `cargo test`: 84 passed, 0 failed, 2 skipped; 6 are new. `npm run build` passes. The dev app ran 33 seconds without an error.
  - **Seen with temporary test code, since removed:** posting macOS's two notifications in the running app woke both loops at once. An address that cannot be reached got its error only at the second try, 15 seconds later. A look-away stored 5 days ahead became 15 minutes, held over 3 forced restarts, and nothing was noted meanwhile. The third quick start went without the Chrome link and the sync; a tenth ended with code 0, with a stand-in for its message.
  - **Slip:** one run put the made-up feed address in the dev app's Keychain. Its dates showed that this run had made the item, and it was deleted.
  - **Not checked:** a real sleep and wake, the messages by eye, a fetcher process that really crashes (only the rule for the second try is tested), noting in the dev run (nobody had used the Mac for 5 minutes, so nothing was noted), and a release build.
- **Dec 31, 2026 · tester, step 2c:** works as asked; a real sleep is still unchecked. #17, #18 and #19 are closed. New: #22 and #23 (low). "Needs the user" is now one list for 2a, 2b and 2c, so older entries that name its points no longer match it.
  - **Checks:** `cargo test`: 84 passed, 0 failed, 2 skipped. `npm run build` passes. The dev app ran 75 seconds while the user was working: 2 app rows with 66 seconds, and it never came to the front. No private data or secret in the diff and the new file.
  - **Time asleep,** calculated for sleeps of 5, 10 and 20 s, 4 minutes and 8 hours over midnight: none is counted, and at most 20 s awake are lost. A sleep that is called off costs at most 25 s. If "will sleep" never came, a sleep of up to about 15 s could be counted (seen with 5 s, not with 20 s).
  - **Against Study Pet's keeper,** 3000 made-up runs: everything is the same except the break suggestion, which comes later after a gap and never earlier. Accepted: only gaps of 16 seconds to 5 minutes count, and it is then closer to 50 minutes of work. The files for labels and streaks are the same.
  - **How:** a copy of the app with its own identity, home folder and stand-ins for the Keychain, the messages and `launchctl`, and macOS's two notifications posted inside it.
  - **Seen in it:** five wakes at once gave two syncs, one after the other. Wakes and "Sync now" during a hanging download waited their turn. A process that hangs or crashes ran exactly twice, an error answer once. Quit during a hang took under a second. Look-away held over a forced kill, ended on time, and noted nothing, also after a wake. The tenth quick start ended with code 0, and the next one counted from 1.
  - **Not checked:** a real sleep and login, the messages and the icon by eye, real keys, the Chrome link and a page during look-away (only read in the code), signing, and a release build.
- **Dec 31, 2026 · lead:** paused at the user's request. Steps 0 to 2c are done, tested and pushed. Step 3.1 had only been read up on, so the code is exactly the tested step 2c. Next: build 3.1, test it with another agent, then 3.2. The app in `release/` waits for the user to install it and do the hand checks.
- **Jan 1, 2027 · lead:** step 3 continues with 3.1. The user installed the step 2c app in Applications; signature checked. It had not been opened yet.
- **Jan 1, 2027 · builder, step 3.1:** Life as a mode, the lists of `labeling.md`, database step 5, a task's page with "Open", and #23 (waiting for a test). No new crate.
  - **Life and the keeper:** a run waits during Life, and "I'm running errands" stops the nudges but leaves the keeper as it was. Details in `spec.md`.
  - **Lists:** Life has LinkedIn, Meet, Zoom and Webex pages, and a few travel, grocery and meal sites. New in Work: LeetCode, NeetCode, Devpost. In Study: Rate My Professors. In Relax: eBay, Etsy. Left out: Amazon (also groceries and work tools), and the Zoom and Webex apps, which are asked about.
  - **Mixed sites:** unknown, and no longer asked about. As with any unknown site, their time takes the label it follows. Reddit would have become an hour of Study after Study, without a nudge, so it stays drift and long stays count as nothing.
  - **Recount:** step 5 drops the saved total of each day with a page on a site that changed lists. The mixed sites that had no label before are not among them: their days come out the same.
  - **Checks:** `cargo test`: 92 passed, 0 failed, 2 skipped; 8 are new. `npm run build` passes. A copy of the dev app ran 30 seconds without an error on a made-up version 4 file: version 5, a copy beside it, the LinkedIn day counted again, the other day kept. Its files were deleted.
  - **Not checked:** the window by eye, a click on "Open", a real Canvas feed, a real slow network, and a release build.
- **Jan 1, 2027 · tester, step 3.1:** works as described, with one medium problem: #24 (Reddit and another Relax site in turns count as Study; fix it before the user installs step 3). New and low: #25, #26, #27. #22 and #23 are closed.
  - **Checks:** `cargo test`: 92 passed, 0 failed, 2 skipped. `npm run build` passes. No private data or secret in the diff. `labeling.md` got one sentence and no new meaning.
  - **How:** a copy of the code with the last commit's rules and database code beside the new ones, and made-up files. The copy also ran 40 seconds with `--resident` and its own home folder. All of it was deleted.
  - **Database step 5:** version 3, version 4 and new files end with the same schema. Every row and id stayed, except the day totals meant to go. Foreign keys are on, and the result is the same with them off. Two made-up failures inside the step left version 4 and every row. The copy is whole, and a second start wrote nothing. 200,000 pages took 0.8 seconds.
  - **Recount:** about 1,200 made-up days in each of 5 time zones, also over midnight: no day whose study or work time changed kept its old total. About half of the dropped days come out the same. A day is dropped only if it still has such a page, so none is lost for want of records, but a page deleted earlier cannot come back. Days before `auto_since` are not counted again, and nothing reads their totals. A recount can also raise a day, not only lower it.
  - **Old rules against new:** 120,000 made-up days without changed sites, with mixed sites, or with the user's own answers: same stretches and totals. 750,000 keeper samples: the same, also for Reddit. In 2,000 more runs Life was like time that is not there.
  - **Mixed sites after Study:** two hours of Docs or ChatGPT after ten minutes of study were 130 minutes of Study in the old code too. New: after three minutes or more of Life they are Life, where LinkedIn used to make them Work. Nobody is asked about these sites any more, so until 3b only "Right now I'm..." can correct them.
  - **Not checked:** the window by eye, a click on "Open", a real Canvas feed, a real slow network, the recount inside the running app (the run ended before its first minute), and a release build.
- **Jan 1, 2027 · fixer, step 3.1:** #24, #25 and #26 are fixed and wait for a test.
  - **#24:** Relax and Reddit next to each other are one stretch for the 3-minute rule. Ten minutes of study, then 20 of Reddit and TikTok in turns: 10 of Study, 20 of Relax. A long stay on Reddit alone is still unknown. Anything else between two short visits (Life, music, Private, an unknown site, a gap) parts them, as it always did for TikTok.
  - **#25, #26:** the limits are in `https` in `ics.rs`, used for reading and opening. The plugin's `open_url`, which "Open" and the Google sign-in call from Rust, asks for no permission (read in its source, 2.7.0).
  - **Recount:** step 5 is unchanged and still covers every day that changes. Reddit itself no longer changes a day's Study or Work time.
  - **Checks:** `cargo test`: 94 passed, 0 failed, 2 skipped; 2 are new. `npm run build` passes. Made-up days, 150,000 of each kind: without Reddit the same result as before the fix, and as the last commit where no list changed; with Reddit the same Study and Work time as the last commit (before the fix, about 1 day in 5 differed); and every day with a changed time has a page that step 5 looks for.
  - **Not checked:** a click on "Open", the Google sign-in, and the running app.
- **Jan 1, 2027 · tester, fixes of step 3.1:** #24, #25 and #26 work and are closed. New: #28 (low, older than 3.1). Nothing found that stops a commit of step 3.1.
  - **Checks:** `cargo test`: 94 passed, 0 failed, 2 skipped. `npm run build` passes. No private data or secret in the diff; there are no new files.
  - **Against the last commit's rules,** with own made-up days: 300,000 without Reddit or a moved site, and 300,000 without Reddit on the new lists, gave the same stretches and totals. 400,000 with Reddit gave the same Study and Work time, never more or less. For the days on the new lists, the last commit's `merge` and `smooth` were used with the new lists and Reddit as Relax.
  - **A glance at Canvas after long Reddit:** it costs no Study time against the last commit. Against the code before the fix it does, as after any Relax site (#28).
  - **Recount:** in 5 time zones and the Mac's own, about 6,000 made-up days, also over midnight: about 1,200 changed, and none kept its old total. On 200 made-up days the running day and the saved total agreed.
  - **The app:** a copy with its own identity, home folder, made-up version 3 file and a stand-in for the Keychain ran twice for about 40 seconds. It reached version 5, counted a LinkedIn day again, and no call from a window failed.
  - **Not checked:** a click on "Open", the Google sign-in, dragging the pet, the bubble, the windows by eye, and a release build.
- **Jan 1, 2027 · builder, step 3.2:** the strip in the notch and the pet in the middle, in `src-tauri/src/notch.rs`, `src-tauri/src/rules/pet.rs` and one page in `src/pet/`. The old floating window is gone. #16 is fixed, waiting for a test.
  - **Update:** Tauri 2.13.1, wry 0.58.3 and tao 0.38.1, as in the notch test; its npm packages are 2.13.0 and 2.13.1. New crate: `tauri-nspanel` 2.1.3, because only a macOS "panel" can be clicked without taking the keyboard, and Tauri has none. With only the update, the tests passed and the old app ran as before.
  - **Where the old pet's functions went:** the click, hide and show, both shortcuts and looking away are at the notch. A click always opens the app now and no longer hides it (P-3); Cmd+Q, Cmd+W and the red button hide it. Dragging is gone (P-1). The bubble is now a line that drops from the notch, with the same words, for nudges, "welcome back", looking away, the break, due tasks, "Did you submit it?" and "What is this for?". Answers are still given in the app window.
  - **Waited for 3.3, built there:** buttons, shrinking after 15 seconds with a count, cards that survive a restart, and holding back all but drift and due tasks in full screen.
  - **Decisions:** the ladder is unchanged; the one minute in the middle is in `rules/pet.rs`. After it the pet speaks from the notch. A click on the pet in the middle does nothing; `Option+Shift+P` sends it away. It does not fly across the screen: it leaves the notch and lands in the middle at the same time. "Looking away until 3:45 PM" is now "Looking away for 15 minutes". While looking away the pet takes its headphones off, because nothing is listened to. Letters are the Mac's own until Inter comes with 3.4.
  - **Checks:** `cargo test`: 104 passed, 0 failed, 2 skipped; 11 are new, one is gone with the old event. `npm run build` passes.
  - **Seen with temporary test code, since removed,** in the dev app with `--resident`: both windows are above the menu bar, cannot take the keyboard and are never the key window. The app in front did not change in any of 9 jumps to the middle, 4 of them while the pet was still on its way home. Points left of, right of and below each window belong to another app. The strip was 301 × 34 around the real notch, and after a made-up screen notification both windows were back in place. The notch's button, called inside its page, opened the app window with the keyboard; hiding it gave the keyboard back, and the strip stayed. A second copy ended with code 0. The page was looked at in Chrome without a window, with made-up states.
  - **Not checked:** the real windows by eye, real clicks, Spaces, full screen, a real second screen, Reduce Motion, VoiceOver, a real drift from start to end, and a release build.
- **Jan 1, 2027 · tester, step 3.2:** not ready to commit: a start with `--resident` takes the keyboard (#29, high, one line to fix). New: #30, #32, #33 and #34 (low) and #31 (medium, older than 3.2). #1 is closed; #16 stays open for #29.
  - **Checks:** `cargo test`: 104 passed, 0 failed, 2 skipped. `npm run build` passes, `npm audit` is clean. Only Tauri, what it needs and `tauri-nspanel` moved in the lock files. No private data or secret in the diff and the new files.
  - **How:** copies of the new code and of the last commit, each with its own identity and home folder, and test code inside. All were stopped and deleted. In about 16 runs they took the keyboard for a few seconds, mostly by #29. The user's installed app ended with code 0 around 12:16, during these tests; why is not known. The tests sent nothing to it, and it was not started again.
  - **Windows:** level 25, all Spaces, beside full screen, never the key or main window, as in the notch test. Hiding, showing, six fast changes, a made-up screen change during a jump, and a killed page process all ended right.
  - **The drift,** with the real keeper on a made-up clock: 30 s, 2, 5 and 6 minutes, coming back, a second nudge, Life, an unknown site, looking away, errands, relaxing, a hidden pet, no samples, and 15 minutes. Place, pose and words were right each time.
  - **Places:** 200,000 made-up screens, and a wide notch, screens on all four sides and a closed lid: the windows were never off the screen, and the strip was at most 1 point off the notch.
  - **Steps 2a to 3.1 in the copy:** Quit ends with code 0, Cmd+Q's item hides and gives the keyboard back, a second copy ends with code 0, the third quick start goes without the Chrome link, a wake is heard, and looking away held over a restart.
  - **Resources:** 0.2% of a core at rest, 0.3% in the last commit; nothing moves when hidden. Contrast of the words: 6.8 to 1 or better.
  - **The old pet's functions:** each is still there or named in the builder's entry, except that a hidden pet now comes back at the next minute of a drift, not at the next sample.
  - **Not checked:** the real windows by eye, real clicks, VoiceOver, Spaces, full screen, a second screen, a real sleep, a start by the real launchd, and a release build.
- **Jan 1, 2027 · lead:** paused at the user's request after the test of 3.2. Steps 0 to 3.1 are pushed. 3.2 is only in the working tree, uncommitted: do not reset or stash it. Next: a new agent fixes #29 (high), #31, #30, #32 and #34, another one retests starts, jumps and the app window, then commit, then 3.3.
- **Jan 1, 2027 · fixer, step 3.2:** #29, #30, #31, #32 and #34 are fixed and wait for a test. #33 is unchanged.
  - **#29:** `.no_activate(true)` for the strip only. Read in `tauri-nspanel` 2.1.3: it makes the app "prohibited" while the window is made, and puts the old policy back before anything else can fail.
  - **#30:** the look is sent from the main thread only, as it is then. A window that has just loaded gets its first look the same way, so that answer cannot arrive after a newer one.
  - **#31:** the pet rocks 3 times at 2 minutes, in the middle, and when it is back in the notch, then holds still. The hop (6) and the headphones' beat (6, as the sound starts) end too. Nothing in `pet.css` runs without an end.
  - **#34:** the three windows may only listen to events (`core:event:allow-listen`), which is less than the tester's `core:event:default`. Everything else they call is the app's own commands. `desktop.json` is deleted. In dev builds the web view's shortcut for its developer tools may no longer work.
  - **Checks:** `cargo test`: 104 passed, 0 failed, 2 skipped; none is new, one now also checks that the lines in the middle name the minute. `npm run build` passes.
  - **How:** a copy of the app with its own identity, home folder and database, without the Keychain, the shortcuts or the monitor, and with test code inside; since deleted.
  - **Seen:** 7 starts with `--resident`, one of them after a forced kill: none came to the front. After that kill, the strip's button, called inside its page, opened the app window with the keyboard; it kept it during a jump to the middle and back, and hiding it gave the keyboard back. #30: wrong in 40 of 40 with the old way of sending, in 0 of 40 with the new. Each movement had ended when looked at again. No page had an error, a made-up task appeared through its event, and 8 other calls were refused in the strip and the app window.
  - **A start without `--resident`** was in front for 0.8 s and then gave the keyboard back, because no window is open yet. Opening the window afterwards works.
  - **Not checked:** WindowServer's processor time, the movements by eye, Reduce Motion, a start by the real launchd, real clicks, and a release build.
- **Jan 1, 2027 · tester, fixes of step 3.2:** #30, #32 and #34 work and are closed. #29 and #31 passed what could be checked, but the screen locked itself during the tests and stayed locked for over an hour, so both stay open, and #16 with #29. No new problem found.
  - **Checks:** `cargo test`: 104 passed, 0 failed, 2 skipped. `npm run build` passes, `npm audit` is clean. No private data or secret in the diff and the two new files.
  - **How:** a copy of the code as an app bundle with its own identity and home folder, without the Keychain and the shortcuts, and with test code inside; the last commit beside it. The user's app was not running before or after.
  - **#29:** 7 starts with `--resident`, 2 of them with the monitor on: none came to the front, looked at about 100 times a second. The app is "accessory" afterwards. Without `--resident`, the last commit is in front for 0.1 s too; the new code was not seen with an unlocked screen. After "OK" in the first message, macOS starts the copy with `--resident` and the double-click then opens the window, so the user should not meet this blink (read in the code).
  - **#31:** nothing runs without an end: rocking 3.6 s, hopping 2.4 s, headphones 5.4 s, the glance 1.8 s. Looked at in Chrome without a window, holding still: a drift has the warm light and its words, "Welcome back!" the blue light and its words, and listening the headphones.
  - **Step 3.2 again, in short:** glance, 2, 5, 6 and 8 minutes and coming back gave the right place, pose and words. Hiding and showing, Cmd+Q's item and a second copy (code 0) worked. This was behind the locked screen, so it says nothing about the keyboard.
  - **Not checked:** with an unlocked screen, a start after a forced kill, jumps, the app window's keyboard, a start without `--resident`, and WindowServer's processor time. Also the real windows by eye, real clicks, Reduce Motion, VoiceOver, a second screen, the real launchd, and a release build.
- **Jan 1, 2027 · lead:** the last live checks of #29 and #31 run by script when the screen is unlocked and nobody touches the Mac. 3.2 is committed when they pass; then 3.3.
- **Jan 1, 2027 · lead:** the last live checks of 3.2 passed on an unlocked, idle screen; #16, #29 and #31 closed. 3.3 starts.
- **Jan 1, 2027 · builder, step 3.3:** the cards, in `src-tauri/src/cards.rs`, `src-tauri/src/rules/cards.rs` and the pet's page. No new crate. Database step 6 adds `card.opened_at`. The lines with "Open the panel and tell me" are gone; how it works is in `architecture.md`, "A card".
  - **Decisions:** "Tasks left" is about tasks due today whose time is not past, not overdue or undated ones; in the morning it comes only within an hour of the day's first activity. "Did you submit it?" comes after tasks left. Later means in an hour, or in half the time left if that is sooner. "Back to ..." names the task that is due next, and is quiet until the next step of the ladder. The app window lists every waiting card with its buttons. Words without buttons (welcome back, looking away, the break) stay lines.
  - **Issue #33:** the pet in the middle has a window of its own that lets clicks through. The shoulders are left.
  - **Checks:** `cargo test`: 123 passed, 0 failed, 2 skipped; 19 are new, and the old tests of the bubble's lines are changed to the cards. `npm run build` passes.
  - **Seen in Chrome without a window,** with made-up states: every card, also with long names and with Reduce Motion; no button leaves its card. Sizes are as in `design.md`. Opening, closing, a card that interrupts another, and two quick clicks end right. Words on the light: 5.6 to 1 or better.
  - **Seen in the real windows,** in a copy with its own identity, made-up data and no monitor, since deleted; its pages' buttons were called by script. All windows are at level 25 and never the key window, and the app in front did not change when cards opened, were answered or came back, nor for the pet in the middle. macOS gives points on the pet in the middle to another window. Two quick clicks stored one answer. After `kill -9` with a card open it waited in the notch. In one run without cards the strip's click opened the app window, as it should.
  - **Not checked:** real clicks, the pointer holding a card, a real full-screen app (only that none is reported without one), "Start", VoiceOver, the app window's new list by eye, a real drift from start to end, and a release build.
- **Jan 1, 2027 · tester, step 3.3:** not ready to commit: #35 and #36 (medium, a few lines each) come first. New and low: #37 to #40. #33 stays open. The screen locked itself before the first live run and stayed locked, so nothing here speaks about the keyboard, drawing, clicks or processor time.
  - **Checks:** `cargo test`: 123 passed, 0 failed, 2 skipped. Type check and bundling pass, `npm audit` is clean. The pages may only listen to events. No private data or secret in the diff and the new files.
  - **How:** a copy with its own identity, home folder and made-up data, without the Keychain, shortcuts, sync and monitor, and with test code inside; since deleted. Rules were run on a made-up clock in the same copy, the pages in Chrome without a window.
  - **Database:** files of versions 3, 4 and 5 and a new one get the same tables; no row lost, a step that fails half way is undone, the copy equals the original, and a second start changes nothing.
  - **Rules:** about 300 made-up stretches of 4 days, also over both clock changes, sleep and a clock set back. Never two open cards, always in order, only due-soon cards while the keeper is on or in full screen, 3 page labels a day at most, each card opened once. Every card ended answered, gone with its reason, or waiting. The few runs that stopped early did so on a click in the seconds around a due time: it is refused, or the card goes at the next check.
  - **Past midnight:** a new day is a new reason. "Remind me later" at 23:40 is overruled at 00:00 by the new day's "Due soon" card, and the morning's "Tasks left" can come just after midnight if you are still working.
  - **Answers:** 60 calls for one card from both windows stored one. Old, unknown and other cards, a made-up button and an address were refused. With the database busy for 2 seconds the answer waits and is stored; busy for longer, it fails after 5 and the card stays. `kill -9` between the card's row and the task's left both as they were.
  - **The drift:** 30 s, 2, 5, 6 and 15 minutes, and the return, as in the spec. "Back to ..." at 2 minutes is quiet only until 5. At 5 minutes it is quiet for the rest of that drift, so at most 10 minutes: at 15 the keeper turns off, as it did before. The blocked site at 10 minutes still comes. A new drift starts the ladder again. The spec does not say any of this yet.
  - **Look:** sizes, corners and light as in `design.md`, also with long, Japanese, Arabic and Vietnamese names, 1, 9 and 99 waiting, and Reduce Motion. Contrast 5.8 to 1 or better. Nothing moves after a card has opened.
  - **First click:** `acceptsFirstMouse` is on in the web view (`wry` 0.58.3, as in the notch test), so the first click on an inactive window should act. Read in the code only.
  - **Hand checks, to change:** point 7 should end with deleting the test task, and point 9 should start with answering every waiting card, or no question opens.
  - **Not checked:** with an unlocked screen: the app in front, points and clicks, frames by eye, and the processor time of the app and WindowServer. Also a real full-screen app, "Start" with a page, the pointer holding a card, VoiceOver, a real sleep, and a release build.
- **Jan 1, 2027 · lead:** the user decided three things for the cards, now in `spec.md`: "Tasks left" counts overdue tasks too, "Back to ..." holds for 2 minutes, "I'm on a break" holds until Study or Work.
- **Jan 1, 2027 · fixer, step 3.3:** #35 to #40 are fixed and wait for a test, and the user's three decisions are built in. How each works is in `issues.md` and in `architecture.md`, "A card". No new crate, no database step.
  - **Decisions:** "Tasks left" has today's tasks first, then overdue ones, the newest first; three rows, then "+4 more" and how many of those are overdue. A task due earlier today counts as overdue. "Back to ..." is quiet for 2 whole minutes, also when 5 minutes of drift fall into them: the jump to the middle then comes at their end. The site block at 10 minutes does not wait for it. "I'm on a break" turns the keeper off, and 5 minutes of Study or Work, the keeper's own rule, or midnight end it. It is stored, so it holds over a restart, and the menu bar icon's menu names it. An unanswered page label goes after the end of the next day and is not made again.
  - **Known:** a site that is already blocked when the user chooses the break stays so for the rest of its 5 minutes, because the extension cannot end a block early. By the keeper's rule the 5 minutes of Study or Work may be made of shorter ones, as long as nobody was away for 5 minutes in between.
  - **Checks:** `cargo test`: 132 passed, 0 failed, 2 skipped, and the separate fetcher test passed; 12 are new, 2 about the old answers are gone. `npm run build` passes.
  - **Nothing else changed in the ladder:** 20,000 made-up days, 15.9 million samples, through the last commit's `drift.rs` with the `pet.rs` from before this change, and through the new ones, with neither button used: every answer of the keeper and every look was the same.
  - **Seen in Chrome without a window,** with made-up answers: "Tasks left" with four or more tasks (560 × 280), with long names and with only an overdue one; in the app window the same words, each page question once, and the focus kept in both lists.
  - **#35 in a copy** with its own identity, made-up data and no monitor, since deleted, on an unlocked and idle Mac: the old way was wrong in 1 of 9 starts, the new way right in 7 of 7 starts and 23 of 23 reloads. The old way was also right in all its reloads, so those prove little. A stored break was there again after each start.
  - **Not checked:** real clicks, a real drift with either button, the menu's words by eye, VoiceOver, and a release build.
- **Jan 1, 2027 · tester, fixes of step 3.3:** passed; 3.3 can be committed. #35 to #40 are closed. #33 stays open for the strips under the shoulders only. New and low: #41 to #44; none has to be fixed first.
  - **How:** a copy with its own identity, made-up data and test code inside, without the Keychain, shortcuts, sync and monitor; since deleted. Buttons were pressed by script in the pages. The runs on screen count only if it was unlocked before and after and nobody had touched the Mac for 30 seconds.
  - **Keyboard:** the app in front, asked every 10 ms, and the key window, every 15 ms, never changed while cards opened, shrank, came back, were answered in the notch and in the middle, or followed each other. "Start" on a typed task opens the app window, as it should, and hiding it gives the keyboard back.
  - **Processor:** WindowServer 2.5 to 2.7% at rest, about 3% with a card open or waiting and 3.5 to 4% after it, 11 to 14% for the second in which one opens; the app 0.2 to 1.5%, and 2 to 4% in that second. Now and then WindowServer went to 50% for some seconds. It did so without the copy too, and no animation ran in the pages then.
  - **Tasks left:** today first, then overdue, "+4 more" with "4 overdue", one task, none today, and nothing for tomorrow only. Handed-in Canvas tasks count as overdue until "Yes" or a tick. If the first task becomes overdue while the card is open, "Start" does nothing until the next check, within a minute.
  - **"Back to ...":** as in the spec, answered at 2, 4.5, 5 and 8 minutes and again each time; in 4,000 random drifts the pet spoke again 2 minutes after each answer, before 5 minutes in the notch, then in the middle. At 15 minutes the keeper goes off without a word.
  - **"I'm on a break":** no nudge, step or card in 12 hours each of Reddit, TikTok, a film site, music, an unknown site and errands; page questions and "Tasks left" waited, "Due soon" came. It held over `kill -9`, with its line in the menu, and ended after 5 minutes of Study and at midnight, without a nudge then. Short looks add up: 10 seconds of Study every 5 minutes end it after 2.5 hours, 1 minute every 10 after 50 minutes.
  - **The ladder without the two buttons:** 16.4 million random samples through the last commit's `drift.rs` and this one: the same answers.
  - **Checks:** `cargo test` 132 and the fetcher test passed, 2 skipped; `npm run build` passes, `npm audit` is clean, and no private data in the diff or the new files.
  - **A mistake of this test:** Chrome, started without a window but with a made-up home folder, made macOS show a Keychain question for about 2 minutes. It closed with that Chrome, and no keychain was changed. Start Chrome with the normal home folder and `--use-mock-keychain`.
  - **Hand checks:** still right. With the notch list they take about an hour, not 20 minutes: point 4 alone is about 20.
  - **Not checked:** real clicks, the pointer holding a card, a real drift in Chrome with its block, a real sleep, clock change or full-screen app, "Start" with a page, VoiceOver, and a release build.
- **Jan 1, 2027 · lead:** 3.3 passed and is committed. The user asked to go on through 3.4, 3b and 4 without stopping between them. Reading Study Pet's real data still needs the user's own yes. #42: "Tasks left" skips tasks that are gone from their source.
- **Jan 1, 2027 · builder, step 3.4:** the app window is black, with Day, Tasks, Wrap up and Settings; #41 to #44 fixed, waiting for a test. Every function of the old window is still there, once. Wrap up no longer repeats the streak line, and its Refresh is the only one.
  - **Decisions:** the timeline has a lane for each mode. "Waiting for you" is above Day's columns. Private is `#C9D1DE`. The page draws the window's shape, so macOS's title bar is gone but its buttons stay. The light is weaker than at the notch, and fields have no fill, because quiet text over the light was only 3.2 to 1. The content security policy is now in every window, in dev too. Inter is named but not shipped.
  - **Checks:** `cargo test`: 133 passed, 0 failed, 2 skipped, and the fetcher's 1. `npm test`: 3 passed. `npm run build` passes. In Chrome without a window, with made-up data: 8 kinds of day, 4 views, 5 sizes, letters up to 28 px: one thing scrolls, nothing is cut off, no policy or script error. Focus kept in every list that changed by itself.
  - **Real window:** a copy with its own identifier, data and HOME ran twice for about 10 seconds while the screen was locked: 1180 × 685, at least 560 × 420, see-through corners, the three buttons in line with the views' names, no policy error in any window, and an inline script, a foreign picture and a foreign address were refused. "End the break" in Day ended it.
  - **Not checked:** the keyboard, dragging and the edge of the window on an unlocked screen, VoiceOver, "End the break" in the menu by a click, and a release build.
- **Jan 1, 2027 · lead:** the user agreed to ship Inter. New dependency `@fontsource-variable/inter` 6.0.3 (fonts only, SIL Open Font License), because design.md asks for Inter and it must work offline. `src/font.css` takes three of its files: Latin, extended Latin, Vietnamese.
- **Jan 1, 2027 · tester, step 3.4:** it passes and can be committed. #41 to #44 are closed. New, all low: #45, #46 and #47. "Needs the user" is one list of 18 points now, written for an update over the app from step 2c.
  - **Real window,** in a copy with its own identifier, data and HOME, each run with the screen unlocked before and after: it opened with the keyboard, kept it through a card in the notch and the pet in the middle, and gave it back each time it was hidden. The strip, both cards and the slime never took it. 1180 × 685, at least 560 × 420, macOS's buttons in line with the views' names. macOS draws nothing behind the page's corners: 0 of 9,600 points at the edge, and all 9,600 with an ordinary background.
  - **Processor:** WindowServer 1.1 to 1.7% with the window open at rest and 1.0 to 1.4% with it hidden; the app 0.2% at most.
  - **Update:** a made-up database at version 4 was upgraded to 6 by the app itself. Every row of every table was kept, and the copy `pet.db.v4` is the same as the old file.
  - **Security:** in all windows an inline or foreign script, style, picture, frame and address were refused, and 10 Tauri calls the pages do not need. Correction to the builder's note: the app window reports two refused inline styles at each load. They are WebKit's own, inside the two pick lists, and change nothing.
  - **Numbers:** 400 random days in Rust and 354 in Chrome, also empty, past midnight and with both clock changes: total, bar, timeline and apps agree, in Day and in Wrap up, and nothing Private has a name. On the night the clocks go back, the hour that comes twice is drawn twice as wide, without a second "1 AM".
  - **Inter** loads from inside the app in all windows, nothing goes to the network, and its license is in the build. 597 made-up cards at the notch and 513 in the middle fit their frames, in all voices.
  - **The focus keeper:** 4.5 million random samples gave the last commit's answers wherever the clock was not set back.
  - **Checks:** `cargo test` 133 and the fetcher's 1 passed, 2 skipped; `npm test` 3; `npm run build` passes, `npm audit` is clean, no private data in the diff or the new files.
  - **Not checked:** real clicks and dragging, the corners by eye, VoiceOver itself, full screen, an outside screen, and a signed release build.
- **Jan 1, 2027 · lead:** 3.4 passed and is committed, so step 3 is complete. The installable app in `release/` is built from that commit. #45 to #47 go into 3b.
- **Jan 1, 2027 · builder, step 3b:** the classifier in the app (`src-tauri/src/classifier.rs`, `training/export_json.py`), one-click fixes, questions about one page, database step 7. #45 to #47 fixed, waiting for a test. No new crate. L-4 is not built; what it needs is stored in `mode_fix`.
  - **The model** is the saved one of experiment 7: scored again on `random5`, it gives the same 89%, macro F1 0.887, and 85 right of 93 answered. Nothing was trained.
  - **Rust against Python:** 1,328 labeled pages, 857 unlabeled pages that were open beside them, 20,000 made-up mixes and 60 tricky titles: the same answer at 60% in all 22,245, largest gap 0.0000000025. There are no other unlabeled visits in `data/`. Words, spaces and lower case were compared for all 1,112,064 characters: only letters newer than Python's Unicode table differ. The names before a page were the same as in `pick_visits.py` for 11,837 made-up pages.
  - **Nothing else changed:** 300,000 random days and 7.3 million keeper samples without fixes and guesses gave the last commit's answers.
  - **Decisions:** in `architecture.md`, "What is in front", "The classifier", "A card" and "Data". A third new column, `least`, keeps past days as they were when a later model has another cutoff. "Pages today" in Day is the place for fixes.
  - **Known:** a page that is guessed to be Relax counts as drift. Study Pet's learned answers decided 220 of the 1,328 labeled visits, on 53 sites; until the history is moved (step 4), the classifier is asked there.
  - **Checks:** `cargo test`: 158 passed, 0 failed, 3 skipped (one is the comparison above, run by itself), and the fetcher's 1; 25 are new. `npm test`: 3 passed. `npm run build` passes. In Chrome without a window, with made-up data: the cards, Day, Settings, one click, the focus kept, "Forget".
  - **Real app,** a copy with its own identifier, HOME, made-up model and no Keychain, shortcuts or monitor, for about 15 seconds on an idle Mac, since deleted: pages sent through the Chrome socket got their guess, a fix changed the day at once, and a wrong mode and an unknown page were refused.
  - **Not checked:** real clicks, a real day with the real model in the app, VoiceOver, the cards in the real notch, and a release build.
- **Jan 1, 2027 · lead:** the user decided that a guess causes drift only from 85% (`spec.md`, "Focus keeper"). Not in the code yet: a fixer adds it after the test of 3b.
- **Jan 1, 2027 · tester, step 3b:** not ready to commit: #48 and #49 (medium, a few lines each) come first, with the 85% rule. New and low: #50 to #52. #45 to #47 closed.
  - **Checks:** `cargo test`: 158 passed, 0 failed, 3 skipped, and the fetcher's 1. `npm test`: 3 passed. `npm run build` gives the same files as `dist/`, `npm audit` finds nothing.
  - **The model** is the one of experiment 7, with the weights unchanged to 9 digits. Own comparison, without the builder's check file: all 1,328 labeled pages the same at 60%, largest gap 0.0000000018. Of 25,044 made-up ones 12 differ by more than 0.0001, and 1 of these in its answer; all 12 have a letter that Python's older Unicode table does not know. Test pages through Rust: 89 of 100 right, 85 of 93 when sure.
  - **Through the app's own lists,** without learned answers, 90 of the 100 test pages get a mode and 85 of these are right. Guessed Relax: 13 from 60%, 11 from 85%, all right.
  - **The names before a page** are as in `pick_visits.py` for 7,995 made-up pages, and were the same live, with restarts, gaps and Private sites, for 1,867.
  - **The 85% rule** fits in one place, `page_signals` in `modes.rs`: the only way a guess reaches the keeper. `sure` is stored with the page, but only the mode is handed on. Tried in a copy as one `CASE`: right for Reddit too.
  - **Signals:** 14,400 combinations as documented, the gate before all. Without model and fixes, 60,000 random days, 3.4 million keeper samples and 4,875 card checks are as in the last commit.
  - **Step 7:** from versions 3 (Study Pet's own code), 4, 5, 6 and new: the same tables, every row kept, the copy whole, a failure undone, a second start without a change. 200,000 pages take 0.6 to 1.3 seconds.
  - **The list with 1 page while the command gave 2:** the window draws its lists again once a minute and after a click. A page noted in between is missing until then. Nothing is lost.
  - **Real app,** a release build with its own identifier, HOME and a made-up model of 2.5 MB, no Keychain, four runs of 26 seconds on an unlocked screen: 37 MB with the model and 33 without, about 1% of a processor, 3 ms for each new title. The app in front did not change, also with a card open, and none of its windows had the keyboard.
  - **Private data:** no site or title of `data/` in the changes, the new files, `dist/` or the built app. Three general product names match, and all were public before.
  - **Not checked:** real clicks and keys in the real window, VoiceOver, a drift from a guess in the real app (only in the rules), a real day with the real model.
- **Jan 1, 2027 · lead:** paused at the user's request after the test of 3b. Steps 0 to 3 are pushed. 3b is only in the working tree, uncommitted: do not reset or stash it. Next:
  1. A new agent fixes #48 and #49 (medium), #50 to #52, and builds the 85% rule in `page_signals` in `modes.rs`, as the tester's report says: a guessed Relax under 0.85 goes to the keeper as "unsure"; labels and the streak stay at 60%.
  2. Another agent retests; then commit, a new app in `release/`, and the command for `model.json`.
  3. Step 4, built and tested on made-up data. Study Pet's real data is read only after the user says yes.
  - If `git push` hangs, the network blocks port 22: use ssh.github.com on port 443 for that push.
- **Jan 1, 2027 · fixer, after the test of 3b:** the 85% rule is in, and #48 to #52 are fixed, waiting for a test. No new crate, table or column.
  - **The 85% rule** is one `CASE` in `page_signals` (`VERY_SURE` in `modes.rs`). A Relax guess from 60 to 85% is an unknown page for the keeper, so it also ends the "15 minutes of Relax in a row", and with the keeper off the pet does not look relaxed on it.
  - **Decision, changed from the builder's:** a page fixed before it was asked about is no longer a test, because the guess may have been in view. Only the first answer, on the card without a guess, is one. The test therefore has fewer of the mistakes the user notices: L-4 has to allow for that.
  - **Decision:** "(3) Chat" and "Chat" are one page when a fix is looked up, up to three digits. Other changing titles are new pages with a guess. A fix still covers all of the stretch it was made on, with the titles that stretch had before.
  - **Known:** a title that goes back and forth between a labeled and another one adds a stretch at each sample: in 8 hours 5,760 rows, 1.1 MB, and 57 ms to label the day in a debug build. Cards still treat "(1) Chat" and "(2) Chat" as two pages until one is fixed.
  - **Old copies, for the lead to decide, not built:** the smallest way is to delete each `pet.db.v*` beside `pet.db` once it is 30 days old, in `open` in `db.rs`, and to run `VACUUM` once then, for what older versions deleted. About 10 lines. Cleaning one site inside each copy needs code for every old version.
  - **`secure_delete` costs nothing that can be measured:** 200,000 pages, 50,000 of them made Private: 0.5 to 0.6 s with and without it, and 0.4 ms for each sample. Without it the name was still 103,315 times in the file, with it 0 times.
  - **Against the code before:** the same labels, totals and streak in 1,500 random days without fixes (3.6 million samples) and 300 with fixes and steady titles. With fixes and changing titles, no sample noted after a fix was under another page's fix; before, 2,985 of 360,415 were. In 40,000 signals only Relax from 60 to 85% differs. In 12,000 card checks no page waited twice (176 before), and no answer given elsewhere was a test.
  - **Checks:** `cargo test`: 169 passed, 0 failed, 3 skipped, and the fetcher's 1; 11 are new. The comparison with Python: the same answer for all 22,245 pages, largest gap 0.0000000025. `npm test`: 3 passed. `npm run build` passes.
  - **Not checked:** the real app and Chrome, the new line in Settings by eye, and a release build.
- **Jan 1, 2027 · tester, fixes of step 3b:** the 85% rule and #48 to #52 pass and are closed. 3b can be committed. New: #53 (low to medium, a few lines, better before the user labels many pages), #54 and #55 (low). `release/` still holds the app from before the fixes: build it again first.
  - **The 85% rule:** 7,296 combinations of site, sureness, guess, fix, answer and declaration, from the stored page to the ladder, as in `spec.md`; the day's totals go by 60% only. A long evening between 60 and 85% is acceptable, because it is rare and as on an unknown page: #54.
  - **Against the code before:** 900 random days and 675,884 samples without fixes gave the same stretches and guesses as `record_page` before the fixes, and without a model the same labels as the last commit. The keeper answered as the last commit's in 2.25 million samples.
  - **Step 7** from versions 0 to 6 and new, with 5 and 30,000 pages: every row kept, the copy whole, the tables as in a new file, 0.25 seconds at most.
  - **Real app,** a release build with its own identifier, HOME, a made-up model and clock, no Keychain, 23 seconds on an unlocked screen: 70% did not nudge, 90% did, and a fix through the command of Day ended the nudge at the next look. The app in front never changed.
  - **Checks:** `cargo test`: 169 passed, 0 failed, 3 skipped, and the fetcher's 1. Same answers as Python for all 22,245 pages. `npm test`: 3 passed. `npm run build` passes, `npm audit` finds nothing. No string of `sites.json` and no site of `data/` in the changes, the new files or `dist/`; the only titles are general words.
  - **Hand checks:** right as they are. Nothing in them tries a nudge from a guess. Someone who installs for the first time must open the app once before the `model.json` lines, which their place after point 18 ensures.
  - **Not checked:** real clicks and keys, whether one of our windows had the keyboard while the other app stayed in front, VoiceOver, a real day with the real model, and how often real pages come back the next day.
- **Jan 1, 2027 · lead:** 3b passed and is committed. #53 to #55 are fixed before the next app goes into `release/`, which still holds step 3 alone.
