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
| 2a | Menu bar icon, no Dock icon, Quit and Cmd+Q; issues 7 to 9 | In progress |
| 2b | Login item, restart after a crash, one copy, off switch | Not started |
| 2c | Wake, stored look-away, parts recover alone | Not started |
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
npm run tauri build -- --bundles app --config src-tauri/tauri.daily.conf.json   # the daily app; not run yet
```

- **Ports:** Vite uses 1430 and 1431. Study Pet keeps 1420 and 1421.
- **Signing:** the daily config still signs with the "Study Pet Local Signing" certificate. It is only a name on this Mac; no new certificate was made.
- **Chrome extension:** load `extension/` unpacked. Its ID is `mcpmeeedcfnaaimdopcllibocmomoeln`, fixed by `key` in `extension/manifest.json`.
- **Database:** to change a table, add a step to the end of `STEPS` in `src-tauri/src/db.rs`. `fixtures/v3.sql` is a made-up Study Pet file to test against. An older `pet.db` is copied to `pet.db.v3` (or its version) before it is upgraded.

## Needs the user

Checks nobody else can do. Empty for now.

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
