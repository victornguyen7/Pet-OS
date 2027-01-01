# Issues

Problems found while building. Newest first in each list. Study Pet's own older list is `~/Pet/docs/KNOWN_ISSUES.md`.

**An entry has:** a number, what goes wrong, how to see it, where in the code, who found it. When closed, add what fixed it and who tested it.

## Open

| # | Problem | How to see it | Where | Found by |
| --- | --- | --- | --- | --- |
| 12 | **Low.** A download that is running when the user chooses Quit goes on without the app: 2 minutes at most, about 6 for an unfinished Google sign-in. It then fails to hand over its answer and prints a panic. Nothing is stored. Smallest fix: accept it, or end the fetcher when its parent is gone. | Quit during a sync with a server that never answers | `run_fetcher` in `src-tauri/src/fetcher.rs` | Tester, step 2a |
| 1 | The step 0 probe twice said "wrong window" for a click on the resting notch | Twice in five runs, before the `.focused(false)` fix; not seen since | Notch window, step 3 | Lead |

## Closed

| # | Problem | Fix | Tested by |
| --- | --- | --- | --- |
| 11 | If macOS hides the menu bar icon, there was no way to quit | "Quit Pet Agent" in the app menu, without a shortcut | Second agent: in a copy of the app, also with the Mac's language set to French for that app, Cmd+Q is only on "Hide Window" and the new item ends the app with code 0. A hidden icon itself was not reproduced |
| 10 | After Cmd+Q or Cmd+W hid the window, Pet Agent stayed the active app and typing went nowhere | `hide_panel` in `src-tauri/src/windows.rs`, now used by every way of hiding, gives the keyboard back | Second agent: in a copy of the app, the app used before was in front again after Cmd+Q, Cmd+W, the close button and a click on the pet; Cmd+Q and the pet click also with the pet hidden, which stayed hidden. A plain hide still shows the fault |
| 9 | Made-up test data used course codes that may be real | Invented codes in every tracked file. The old ones are still in the public git history | Second agent: no old code left in tracked or new files; the changed tests check the same things |
| 8 | The message said "Your data was left as it was", which is not always so | "Your data is still in this file", only if the file exists and is not empty | Second agent: code and its unit test (damaged file, missing file) |
| 7 | An error in `setup` after the database was open aborted the app with code 134 | Both errors are logged and the app carries on | Second agent: with a number as the feed address the app runs, shows trouble, and Quit works. The shortcut plugin's error was only read in the code |
| 6 | A `pet.db` from a newer app was opened as if it were fine | `open` in `src-tauri/src/db.rs` refuses it with a message. SQLite still finishes work a crash left in a journal | Second agent: version 5, also with an unfinished WAL or journal. No row lost, no table added, no copy made |
| 5 | Three comments pointed to a guide that was not copied | A generic `docs/google_calendar_oauth.md` | Second agent: file name, folders, scope, time limit and error texts match the code |
| 4 | If the database could not be opened, copied or upgraded at start, the user saw nothing and the app aborted | A macOS message, then exit code 0. What is left: #7 and #8 | Second agent: 12 made-up failures, each with the right text and code 0 |
| 3 | `npm audit` reported 1 critical problem in Vite | Vite 8.4.6, in `package-lock.json` only | Second agent: audit clean, build passes, only Vite and its own dependencies changed |
| 2 | Every click on the notch took the keyboard | `.focused(false)` on the panel's web view, `notch-test/src/main.rs:119` | The user, 8 of 8 clicks on the trial copy |
