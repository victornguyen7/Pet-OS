# Issues

Problems found while building. Newest first in each list. Study Pet's own older list is `~/Pet/docs/KNOWN_ISSUES.md`.

**An entry has:** a number, what goes wrong, how to see it, where in the code, who found it. When closed, add what fixed it and who tested it.

## Open

| # | Problem | How to see it | Where | Found by |
| --- | --- | --- | --- | --- |
| 6 | A `pet.db` from a newer app is opened as if it were fine, with no message. An older app then writes to tables it does not know, and makes dropped ones again. Same as Study Pet, but later steps change more. Smallest fix: `open` refuses a version above `STEPS.len()` | Set `PRAGMA user_version = 9` on a made-up file and open it | `open` in `src-tauri/src/db.rs:130` | Tester, step 1 |
| 5 | Three comments point to `docs/google_calendar_oauth.md`, which was not copied. **Tester:** right, comments only. Copy the guide: connecting Google needs it | Search for the name | `src/panel/main.ts:195`, `feeds.rs:210`, `fetcher.rs:25` | Builder, step 1 |
| 4 | If the database cannot be copied or upgraded at start, the app ends with an error in the log and the user sees nothing. `architecture.md` wants a message. Same as Study Pet; worse once macOS restarts the app by itself, so fix it in step 2. **Tester:** seen; it aborts with code 134, so macOS would start it again and again. The data stays whole | Put a folder named `pet.db.v3` beside a version 3 `pet.db` and start the app | `setup` in `src-tauri/src/lib.rs` | Builder, step 1 |
| 3 | `npm audit` reports 1 critical problem in Vite 8.3.0 to 8.3.6, which Study Pet's lock file pins. It is in the dev server only, not in the built app. Not changed, because step 1 keeps the pinned packages. **Tester:** low risk here, since the server listens only on this Mac. 8.3.7 and later fix it, inside `^8`; `npm update vite` gives 8.4.6 and a clean audit | `npm audit` | `package-lock.json` | Builder, step 1 |
| 1 | The step 0 probe twice said "wrong window" for a click on the resting notch | Twice in five runs, before the `.focused(false)` fix; not seen since | Notch window, step 3 | Lead |

## Closed

| # | Problem | Fix | Tested by |
| --- | --- | --- | --- |
| 2 | Every click on the notch took the keyboard | `.focused(false)` on the panel's web view, `notch-test/src/main.rs:119` | The user, 8 of 8 clicks on the trial copy |
