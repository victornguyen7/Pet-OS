# Google Calendar by sign-in

How Pet Agent reads Google Calendar through a Google account, and how to set up the Google Cloud project it needs. A secret iCal address or an uploaded .ics file works without any of this.

The code is in `feeds.rs` (client file, token, saving), `fetcher.rs` (sign-in and download) and `src/panel/main.ts` (Settings).

## What is stored where

| Thing | Where |
| --- | --- |
| Refresh token | macOS Keychain. Service: the app identifier (`com.hiennguyen.petagent`, or `com.hiennguyen.petagent.dev` for the dev app). Account: `google_refresh_token` |
| OAuth client | `google_client.json` beside `pet.db`: this folder for the dev app, `~/Library/Application Support/com.hiennguyen.petagent/` for the daily app. Git ignores it. Never commit it |
| "Connected by account" | `setting` table, key `feed_account_google`. Only a marker, no secret |
| Access token | Nowhere. The fetcher asks for a fresh one at each sync |

The Keychain protects the token on disk. Another program running as the same user can still ask for it.

## How it works

- **Signing in:** the fetcher opens the browser and waits on `127.0.0.1`, at a free port, for up to 5 minutes. It uses PKCE and checks the `state` value.
- **Access:** read-only (`https://www.googleapis.com/auth/calendar.readonly`), primary calendar only.
- **Syncing:** events get the same key as in an .ics file, so changing from a file to an account updates them in place.
- **Disconnect** deletes the token from the Keychain. It does not revoke access at Google; do that on your Google account page.

## Setting up the Cloud project

Needed once. Google renames these pages now and then; if a label differs, pick the nearest match.

1. **Sign in** at <https://console.cloud.google.com>. A personal account is easiest: work and school accounts often cannot create projects.
2. **Create a project.** Project picker at the top, then "New project". Name it `Pet Agent`, and make sure it is selected afterwards.
3. **Turn on the Calendar API.** "APIs & Services", "Library", "Google Calendar API", "Enable".
4. **Set up the consent screen.** "APIs & Services", "OAuth consent screen", "Get started".
   - App name: `Pet Agent`. Support and contact email: your own.
   - Audience: **External**.
   - The optional "Data Access" page can be skipped: the app asks for its access itself.
5. **Add a test user.** "Audience", "Test users", "Add users": the account whose calendar you want to read.
6. **Create the client.** "Clients", "Create client".
   - Application type: **Desktop app**. Name: `Pet Agent desktop`.
   - Choose **Download JSON** straight away: the secret is shown only now.
   - Save the file, unchanged, as `google_client.json` in the folder given above. Each app needs its own copy.
7. **Sign in from Pet Agent:** Settings, "Sign in with Google".

While the project's status is "Testing", Google ends each sign-in after 7 days. Settings counts them down. Moving the project to "In production" is expected to lift this; not confirmed.

## If it does not work

| What you see | What it means |
| --- | --- |
| "Google hasn't verified this app" | Normal for your own project. Choose "Continue" |
| "Access blocked", with the administrator or `admin_policy_enforced` | The account's organization blocks unapproved apps. Use an iCal address or a file |
| "Access blocked", with `access_denied` and test users | Step 5 was missed, or a different account signed in |
| A 403 error | The Calendar API is probably off: step 3 |
| "put the Google client file at ..." | `google_client.json` is missing or cannot be read |
| "... is not a "Desktop app" client file" | The client in step 6 has another type |
| "Sign-in was not completed" | It was refused or took over 5 minutes. Nothing changed; try again |
| "Google sign-in has expired; sign in again" | The 7 days are over, or access was revoked. Events already stored stay |
