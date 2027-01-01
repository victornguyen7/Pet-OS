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
| 2c | Wake, stored look-away, parts recover alone; issues 17 to 19 | In progress |
| 3 | Notch, cards, Life, task addresses, black app | Not started |
| 3b | Classifier and fixes | Not started |
| 4 | Move the history, measure a day | Not started |
| 4b | Retraining from fixes | Waits for a few weeks of fixes |
| 5 | Agent | Dropped: the user's own classifier is the only model |
| 6 | Publish | Not started |

## Commands

Run these in `/Users/hiennguyen/PetAgent`. Only one cargo command at a time: the Mac has 8 GB of memory.

```bash
npm ci                                  # once, and after package-lock.json changes
npm run build                           # type check, and bundle the windows
(cd src-tauri && cargo build)
(cd src-tauri && cargo test)            # some tests use the real Keychain, under com.hiennguyen.petagent.test*
npm run tauri dev                       # starts the dev app, "Pet Agent Dev", with pet.db in this folder
npm run tauri build -- --bundles app --config src-tauri/tauri.daily.conf.json   # the daily app, for /Applications
```

- **Ports:** Vite uses 1430 and 1431. Study Pet keeps 1420 and 1421.
- **Signing:** the daily config still signs with the "Study Pet Local Signing" certificate. It is only a name on this Mac; no new certificate was made.
- **Chrome extension:** load `extension/` unpacked. Its ID is `mcpmeeedcfnaaimdopcllibocmomoeln`, fixed by `key` in `extension/manifest.json`.
- **Database:** to change a table, add a step to the end of `STEPS` in `src-tauri/src/db.rs`. `fixtures/v3.sql` is a made-up Study Pet file to test against. An older `pet.db` is copied to `pet.db.v3` (or its version) before it is upgraded.

## Needs the user

Checks nobody else can do.

**Step 2a, menu bar icon and quitting.** Start the app with `npm run tauri dev`.

1. Click another app and wait 5 seconds. Look at the menu bar in light and in dark mode. The slime is easy to read and has open eyes (watching). There is no Dock icon.
2. Rest the pointer on the icon, then click it. Both say the state in words.
3. Choose "Look away for 15 minutes". The slime is crossed out, and the menu says "Stop looking away". Choose that: the eyes are back within 5 seconds.
4. Choose "Hide pet", then "Show pet". Do the same with `Option+Shift+P`; the menu follows.
5. With no sound playing in Chrome, touch nothing for 6 minutes. The icon becomes an outline with closed eyes (idle).
6. Go to another Space and choose "Open app". The window opens there, and typing works without a click. Try it once over a full-screen app, and once after minimizing the window with Cmd+M.
7. In the window's task field, try Cmd+A, Cmd+C, Cmd+V, Cmd+X and Cmd+Z.
8. Press Cmd+Q, open the app again, press Cmd+W, open it again and click the red close button. Each only hides the window; the pet and the icon stay, and typing goes to the app you used before. Open it again and press Cmd+H: the pet is hidden too, and "Show pet" brings it back. Try Cmd+Q once with the window in full screen too.
9. Choose "Quit". The pet and the icon are gone. Start it again, open the app and choose "Quit Pet Agent" in the app menu, beside the Apple menu: the same.
10. Start it again, then log out of the Mac. Terminal may ask about running processes, because it started the app; Pet Agent itself does not hold the logout up.

**Step 2b, starting and staying on.** These use the daily app, so your real login items change. Quit Study Pet first: both use `Option+Shift+P`. Build with the last command under "Commands"; macOS may ask for your password to use the signing certificate. Then, for each new build, Quit Pet Agent and run:

```bash
rm -rf "/Applications/Pet Agent.app" && ditto "src-tauri/target/release/bundle/macos/Pet Agent.app" "/Applications/Pet Agent.app"
```

Delete the copy in `src-tauri/target/release/bundle` afterwards, so you never open that one by mistake: opening it would make macOS start that copy from then on. After the checks Pet Agent starts at every login. To go back to Study Pet, turn the switch in point 8 off and Quit Pet Agent, or remove it.

1. **First start.** Double-click it in Applications. One message says that it stays on, with "OK" and "Don't stay on". Choose OK. Within a few seconds the pet and the app window are there, in front, and typing works. No Dock icon appears, not even briefly. macOS may say that a background item was added. This must print `state = running`:
   `launchctl print gui/$(id -u)/com.hiennguyen.petagent | grep -m1 "state ="`
2. **Double-click while running,** with the window hidden, then with another app in front, then on another Space. Each time the window comes to the front, and there is still one pet and one menu bar icon.
3. **Forced kill.** Wait 2 minutes after the start. Put the cursor in a text in another app, run the next line in Terminal, and go on typing in the other app. The pet is back in about 10 seconds, and no letter is lost.
   `sleep 5; pkill -9 -f "Pet Agent.app/Contents/MacOS/pet-agent --resident"`
4. **Crash loop.** Do that kill again twice, each time as soon as the pet is back. Now the icon shows trouble, and its menu says that it kept crashing. Quit and open the app: the trouble is gone.
5. **Quit.** Choose Quit and wait a minute. It stays gone. Open it: the pet is back.
6. **Log in again.** Quit, log out and log in. The pet is there within 3 seconds, without the app window. Then restart the Mac once: the same.
7. **Accessibility.** Allow it from Settings, then log out and in. Settings still says "allowed", now that macOS starts the app.
8. **Off switch.** In Settings, turn "Stay on all the time" off. The app goes on, and `~/Library/LaunchAgents/com.hiennguyen.petagent.plist` is gone. Log out and in: no pet. Open the app: the pet is there, without a question. Turn the switch on, Quit, and open it again: it stays on as before.
9. **Saying no.** Only if you want to check it: remove everything (below), build and install it again, and choose "Don't stay on". The pet runs, and the switch in Settings is off.

**To remove it all again** (this deletes what Pet Agent recorded; Study Pet is not touched), choose Quit first, then run:

```bash
launchctl bootout gui/$(id -u)/com.hiennguyen.petagent      # an error only means that it was not loaded
rm -f  ~/Library/LaunchAgents/com.hiennguyen.petagent.plist
rm -rf "/Applications/Pet Agent.app" ~/Library/"Application Support"/com.hiennguyen.petagent
rm -f  ~/Library/"Application Support"/Google/Chrome/NativeMessagingHosts/com.hiennguyen.petagent.json
rm -rf ~/Library/Caches/com.hiennguyen.petagent ~/Library/WebKit/com.hiennguyen.petagent
rm -f  ~/Library/Preferences/com.hiennguyen.petagent.plist
```

The names must end in `petagent`: `com.hiennguyen.pet` is Study Pet. In Keychain Access, delete the items named `com.hiennguyen.petagent`. In System Settings, remove Pet Agent from Accessibility.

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
