# Issues

Problems found while building. Newest first in each list. Study Pet's own older list is `~/Pet/docs/KNOWN_ISSUES.md`.

**An entry has:** a number, what goes wrong, how to see it, where in the code, who found it. When closed, add what fixed it and who tested it.

## Open

| # | Problem | How to see it | Where | Found by |
| --- | --- | --- | --- | --- |
| 9 | Some made-up test data and one comment use course codes that may be real ones (rule 6). They are already in the public repository. Smallest fix: use invented codes, such as `MATH 101`, in all of them. | Read the course names | `src-tauri/fixtures/`, `src-tauri/src/ics.rs:393` and its tests, `lib.rs` tests, `tasks.rs:131` | Tester, fixes before step 2 |
| 8 | "Your data was left as it was" is not exact when an upgrade fails partway: the steps before the failed one stay, and missing tables are added. No row is lost, and the copy is whole. It is also wrong when there is no file yet. Smallest fix: say "Your data is still in this file", and only if the file exists. | Start with a version 1 file that already has `task.hidden_at`: it ends at version 2 | `open_failed_text` in `src-tauri/src/db.rs` | Tester, fixes before step 2 |
| 7 | After the database is open, an error in `setup` still aborts the app with code 134 and no message. In step 2 macOS would start it again and again. `move_feed_urls_to_keychain` is the one that matters: the same bad file fails at every start. The shortcut plugin has the same `?`. Smallest fix: log both errors and go on, as `browser::start` does. | Version 4 file with the number 5 (not text) as `feed_url_canvas` in `setting` | `setup` in `src-tauri/src/lib.rs:62`, and the plugin's `)?;` below it | Tester, fixes before step 2 |
| 1 | The step 0 probe twice said "wrong window" for a click on the resting notch | Twice in five runs, before the `.focused(false)` fix; not seen since | Notch window, step 3 | Lead |

## Closed

| # | Problem | Fix | Tested by |
| --- | --- | --- | --- |
| 6 | A `pet.db` from a newer app was opened as if it were fine | `open` in `src-tauri/src/db.rs` refuses it with a message. SQLite still finishes work a crash left in a journal | Second agent: version 5, also with an unfinished WAL or journal. No row lost, no table added, no copy made |
| 5 | Three comments pointed to a guide that was not copied | A generic `docs/google_calendar_oauth.md` | Second agent: file name, folders, scope, time limit and error texts match the code |
| 4 | If the database could not be opened, copied or upgraded at start, the user saw nothing and the app aborted | A macOS message, then exit code 0. What is left: #7 and #8 | Second agent: 12 made-up failures, each with the right text and code 0 |
| 3 | `npm audit` reported 1 critical problem in Vite | Vite 8.4.6, in `package-lock.json` only | Second agent: audit clean, build passes, only Vite and its own dependencies changed |
| 2 | Every click on the notch took the keyboard | `.focused(false)` on the panel's web view, `notch-test/src/main.rs:119` | The user, 8 of 8 clicks on the trial copy |
