import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { answerCard, type Card } from "../card";
import { onStreak, type StreakState } from "../streak";
import { axis, type Span } from "./timeline";

// Mirrors streak_input() in src-tauri/src/db.rs
type Day = {
  minutes: Record<string, number>; // "YYYY-MM-DD" -> minutes of study and work
  modes: Record<string, "study" | "work">; // which of the two had more of that day
  today: string;
  threshold: number;
};

// Mirrors Task in src-tauri/src/tasks.rs
type Task = {
  id: number;
  title: string;
  course: string | null;
  due: string | null; // "YYYY-MM-DD"
  estimate_min: number | null;
  done: boolean;
  source: Source | null; // where it was imported from
  removed: boolean; // imported, and no longer in its source's feed
  page: boolean; // it has a page to open at its source
  same_as: { id: number; title: string; source: Source } | null; // a typed task's likely imported copy
  left_min: number | null; // minutes until it is due; 0 or less: overdue
  soon: boolean; // the time left until it is due is under twice the work left
  ask_submitted: boolean; // imported and past due: the feed can't say whether it was handed in
};
// Mirrors courses() in src-tauri/src/tasks.rs
type Course = { course: string; open: number; hidden: boolean };

type Source = "canvas" | "google";
const sourceNames = { canvas: "Canvas", google: "Google Calendar" };
// Mirrors feed_list() and store_feed() in src-tauri/src/feeds.rs
type Feed = {
  source: Source;
  set: boolean;
  file: boolean; // set from an uploaded .ics file rather than an address
  account: boolean; // set by signing in (Google only)
  signed_in_at: string | null; // null for a sign-in made before the time was kept
  // ok_at: the last good sync, kept while syncs fail
  status: { at: string; error?: string; ok_at?: string | null; tasks?: number; events?: number } | null;
};
// Mirrors events_today() in src-tauri/src/feeds.rs
type CalendarEvent = { title: string; start_at: string; end_at: string; all_day: boolean };

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const threshold = $<HTMLInputElement>("threshold");

function el(tag: string, text = "", className = "") {
  const e = document.createElement(tag);
  e.textContent = text;
  e.className = className;
  return e;
}

/** A button that is the same one after its list is drawn again, by `key`. */
function keyed(key: string, text: string, click: () => unknown, className = "") {
  const b = el("button", text, className) as HTMLButtonElement;
  b.dataset.key = key;
  b.onclick = click;
  return b;
}

/** Draws a list again. The keyboard focus stays on its button, or in the list (or the view) if that is gone. */
function redraw(list: HTMLElement, rows: HTMLElement[]) {
  const had = document.activeElement;
  const inside = had instanceof HTMLElement && list.contains(had);
  list.replaceChildren(...rows);
  if (!inside) return;
  const same = [...list.querySelectorAll<HTMLElement>("[data-key]")].find((e) => e.dataset.key === had.dataset.key);
  list.tabIndex = -1;
  (same ?? (list.checkVisibility() ? list : list.closest("main")))?.focus({ preventScroll: true });
}

/** Runs a backend call and shows its error, if any, in the panel. */
async function run(call: () => Promise<unknown>) {
  try {
    await call();
    $("error").textContent = "";
  } catch (e) {
    $("error").textContent = `That didn't work: ${e}`;
  }
}

function duration(minutes: number) {
  if (minutes < 1) return "under 1 min";
  const m = Math.floor(minutes);
  return [m >= 60 && `${Math.floor(m / 60)} h`, m % 60 && `${m % 60} min`].filter(Boolean).join(" ");
}
const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
const capital = (word: string) => word[0].toUpperCase() + word.slice(1);
const dayName = (date: string) =>
  // noon avoids daylight-saving edges
  new Date(`${date}T12:00:00`).toLocaleDateString([], { weekday: "long", month: "long", day: "numeric" });

// ---- view switcher ----

const views = [...document.querySelectorAll<HTMLButtonElement>("nav button")];
function show(view: string) {
  for (const b of views) {
    if (b.dataset.view === view) b.setAttribute("aria-current", "page");
    else b.removeAttribute("aria-current");
    $(b.dataset.view!).hidden = b.dataset.view !== view;
  }
}
for (const button of views) button.onclick = () => show(button.dataset.view!);

// ---- tasks: quick add, then a checkbox and a delete button per task ----

const taskText = $<HTMLInputElement>("task-text");
const filters = [...document.querySelectorAll<HTMLButtonElement>("#task-filter button")];
let filter = "today";

for (const button of filters)
  button.onclick = () => {
    filter = button.dataset.filter!;
    for (const b of filters) b.setAttribute("aria-pressed", String(b === button));
    run(loadTasks);
  };

/** When a task is due, in words, and how urgent that is (panel.css). */
function dueText(t: Task): [text: string, className: string] {
  if (!t.due) return ["", ""];
  const today = new Date().toLocaleDateString("en-CA"); // "YYYY-MM-DD"
  const day =
    t.due === today
      ? "today"
      : // noon avoids daylight-saving edges
        new Date(`${t.due}T12:00:00`).toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" });
  if (!t.done && t.left_min !== null && t.left_min <= 0) return [`Overdue: was due ${day}`, "late"];
  return [`Due ${day}`, t.due === today && !t.done ? "due" : ""];
}

const LEFT_SHOWN = 5;
/** Day's short list: like the "Tasks left" card, today's first, then overdue, the newest first; then undated ones. */
function showLeft(tasks: Task[]) {
  const rank = (t: Task) => (t.left_min === null ? 2 : t.left_min <= 0 ? 1 : 0);
  const left = tasks
    .filter((t) => !t.done && !t.removed)
    .sort((a, b) => rank(a) - rank(b) || Math.abs(a.left_min ?? 0) - Math.abs(b.left_min ?? 0));
  const rows = left.slice(0, LEFT_SHOWN).map((t) => {
    const li = el("li");
    const open = keyed(String(t.id), "", () => run(() => showTask(t.id)));
    open.append(el("span", t.title), el("span", ...dueText(t)));
    li.append(open);
    return li;
  });
  if (left.length > LEFT_SHOWN) {
    const li = el("li");
    li.append(keyed("more", `+${left.length - LEFT_SHOWN} more`, () => show("tasks")));
    rows.push(li);
  }
  redraw($("left"), rows.length ? rows : [el("li", "Nothing left for today.", "empty")]);
}

async function loadTasks() {
  const all = await invoke<Task[]>("list_tasks");
  const now = new Date().toLocaleDateString("en-CA"); // "YYYY-MM-DD"
  // Today: due today or overdue, undated, and the ones checked off today (list_tasks returns no older done ones)
  const today = all.filter((t) => t.done || t.due === null || t.due <= now);
  showLeft(today);
  const tasks = filter === "all" ? all : today;
  const rows = tasks.map((t) => {
    const li = el("li", "", t.done ? "task done" : "task");
    li.id = `task-${t.id}`;
    const label = el("label");
    const box = el("input") as HTMLInputElement;
    box.type = "checkbox";
    box.dataset.key = `${t.id}:done`;
    box.checked = t.done;
    const done = (on: boolean) =>
      run(async () => {
        await invoke("set_task_done", { id: t.id, done: on });
        await loadTasks();
      });
    box.onchange = () => done(box.checked);
    const [due, urgency] = dueText(t);
    const details = [t.course, due, t.estimate_min && duration(t.estimate_min), t.removed && t.source && `removed from ${sourceNames[t.source]}`];
    const text = el("span", t.title);
    text.append(el("small", details.filter(Boolean).join(" · "), urgency || "quiet"));
    label.append(box, text);

    const extras = el("span", "", "row");
    const add = (name: string, label: string, text: string, click: () => unknown) => {
      const b = keyed(`${t.id}:${name}`, text, click);
      b.setAttribute("aria-label", label);
      extras.append(b);
    };
    if (t.soon) extras.append(el("span", "start soon", "soon"));
    // stands in for Canvas submission status, which the feed does not carry
    if (t.ask_submitted) add("yes", `Did you submit it? Yes, ${t.title} was submitted: check it off`, "Did you submit it? Yes", () => done(true));
    if (t.page) add("open", `Open the page of ${t.title}`, "Open", () => run(() => invoke("open_task", { id: t.id })));
    const same = t.same_as;
    if (same) {
      // only a suggestion: the two become one task when the user says so
      const words = `Same as “${same.title}” from ${sourceNames[same.source]}? Merge`;
      add("merge", words, words, () =>
        run(async () => {
          await invoke("merge_task", { typed: t.id, imported: same.id });
          await loadTasks();
        }),
      );
    }
    add("delete", `Delete task ${t.title}`, "×", () =>
      run(async () => {
        await invoke("delete_task", { id: t.id });
        await loadTasks();
      }),
    );
    li.append(label, extras);
    return li;
  });
  redraw(
    $("task-list"),
    rows.length ? rows : [el("li", all.length ? "Nothing for today. The rest is under All." : "No tasks yet. Type one above.", "empty")],
  );
}

$<HTMLFormElement>("add-task").onsubmit = (e) => {
  e.preventDefault();
  run(async () => {
    await invoke("add_task", { text: taskText.value });
    taskText.value = "";
    await loadTasks();
  });
};

/** Draws a list again, unless it already shows just this. */
const shown: Record<string, string> = {};
function fill(list: string, data: unknown, rows: () => HTMLElement[]) {
  const now = JSON.stringify(data);
  if (shown[list] === now) return;
  shown[list] = now;
  redraw($(list), rows());
}

// N-6: every button of the cards in the notch is here too. Page labels are in the list of loadAsks
let pages: Card[] = [];
async function loadCards() {
  const all = await invoke<Card[]>("cards");
  const cards = all.filter((c) => c.kind !== "page");
  const before = JSON.stringify(pages);
  pages = all.filter((c) => c.kind === "page");
  $("waiting").hidden = !cards.length;
  // without the time left: it is not shown here, and changes every minute
  fill("waiting-list", cards.map((c) => ({ ...c, left: "" })), () =>
    cards.map((c) => {
      const li = el("li");
      const buttons = el("span", "", "row");
      for (const [i, { answer, text }] of c.buttons.entries()) {
        const main = i === 0 && c.buttons.length > 1;
        const b = keyed(`${c.id}:${answer}`, text, () => run(() => answerCard(c, answer).finally(loadCards)), main ? "main" : "");
        b.setAttribute("aria-label", `${text}: ${c.title}`);
        buttons.append(b);
      }
      const text = el("div", "", "what");
      const line = (name: string, due: string, late: boolean) => {
        const p = el("p", due && name ? `${name} · ` : name);
        p.append(el("span", due, late ? "late" : "due"));
        return p;
      };
      text.append(el("strong", c.title), el("p", c.sub, c.late ? "late" : c.kind === "due" || c.kind === "tasks" ? "due" : "quiet"));
      if (c.kind === "tasks") text.append(...c.rows.map((row) => line(...row)));
      if (c.kind === "submitted" || c.kind === "tasks") text.prepend(el("p", c.top, "quiet"));
      li.append(text, buttons);
      return li;
    }),
  );
  if (JSON.stringify(pages) !== before) await Promise.all([loadAsks(), loadPages()]); // a page whose test waits is not in Day's list
}

// "Start" on a card, for a task without a page: shows it in the list
async function showTask(id: number) {
  show("tasks");
  filters[1].click(); // All: it may be due on another day
  await loadTasks();
  $(`task-${id}`)?.scrollIntoView({ block: "center" });
  $(`task-${id}`)?.querySelector("input")?.focus();
}

// ---- imports: today's calendar events, and the feed addresses in Settings ----

const clock = (at: string | number) => new Date(at).toLocaleTimeString([], { timeStyle: "short" });

async function loadEvents() {
  const events = await invoke<CalendarEvent[]>("list_events");
  if (!events.length) return $("events").replaceChildren(el("li", "Nothing on the calendar today.", "empty"));
  $("events").replaceChildren(
    ...events.map((e) => {
      const li = el("li");
      const when = e.all_day ? "All day" : e.end_at === e.start_at ? clock(e.start_at) : `${clock(e.start_at)} – ${clock(e.end_at)}`;
      li.append(el("span", when, "when"), el("span", e.title));
      return li;
    }),
  );
}

// Google ends a sign-in after this many days while the Cloud project is in "Testing"
// (docs/google_calendar_oauth.md). Take the countdown out when the project is "In production".
const SIGN_IN_DAYS = 7;
/** " Sign in again in 3 days." for a sign-in whose time is known, else "". */
function signInLeft(signedInAt: string | null, now = Date.now()) {
  if (!signedInAt) return "";
  const days = Math.ceil((Date.parse(signedInAt) - now) / 864e5) + SIGN_IN_DAYS;
  return days > 0 ? ` Sign in again in ${plural(days, "day")}.` : " The sign-in has run out: sign in again.";
}

function feedStatus(f: Feed) {
  if (!f.set) return "Not connected.";
  if (!f.status) return "Not synced yet.";
  const left = signInLeft(f.signed_in_at);
  if (f.status.error) return `Last sync failed at ${clock(f.status.at)}: ${f.status.error}.${left}`;
  const counts = [f.status.tasks && plural(f.status.tasks, "assignment"), plural(f.status.events ?? 0, "event")];
  return `${f.account ? "Signed in. Synced" : f.file ? "Read from your file" : "Synced"} at ${clock(f.status.at)}: ${counts.filter(Boolean).join(", ")}.${left}`;
}

/** Today says so when a connected feed has gone a day without a good sync; the reason is in Settings. */
async function loadStale() {
  const lines = (await invoke<Feed[]>("feeds")).flatMap((f) => {
    if (!f.set || !f.status) return [];
    const ok = f.status.error ? f.status.ok_at : f.status.at;
    if (!ok) return [`${sourceNames[f.source]} has never synced.`];
    if (Date.now() - Date.parse(ok) < 24 * 60 * 60 * 1000) return [];
    const when = new Date(ok).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" });
    return [`${sourceNames[f.source]} has not synced since ${when}.`];
  });
  $("stale").hidden = !lines.length;
  $("stale").textContent = lines.length ? `${lines.join(" ")} This list may be out of date; see Settings.` : "";
}

async function loadFeeds() {
  // a sync can finish while an address is being typed; redrawing would wipe it
  if ($("feeds").querySelector<HTMLInputElement>("input[type=password]:focus, input[type=password]:not(:placeholder-shown)")) return;
  const feeds = await invoke<Feed[]>("feeds");
  redraw(
    $("feeds"),
    feeds.map((f) => {
      const name = sourceNames[f.source];
      const form = el("form", "", "feed") as HTMLFormElement;
      const input = el("input") as HTMLInputElement;
      input.type = "password"; // the address is a secret, so it is never shown back
      input.required = true;
      input.autocomplete = "off";
      input.placeholder = f.account
        ? "Signed in. Paste an address to replace it"
        : f.file
          ? "Using your file. Paste an address to replace it"
          : f.set
            ? "Saved. Paste a new address to replace it"
            : "Paste the feed address";
      input.setAttribute("aria-label", `${name} feed address`);
      const status = el("p", feedStatus(f), f.status?.error ? "late" : "quiet");
      const saveButton = el("button", "Save");
      saveButton.dataset.key = `${f.source}:save`;
      const save = (command: string, args: object) => {
        input.value = "";
        if (document.activeElement === input) saveButton.focus(); // loadFeeds leaves a field that is being typed in alone
        status.textContent = "Syncing…";
        run(() => invoke(command, { source: f.source, ...args }).finally(loadFeeds));
      };
      const set = (url: string) => save("set_feed", { url });
      form.onsubmit = (e) => {
        e.preventDefault();
        set(input.value);
      };
      // for a calendar with no feed address: an exported .ics file, read here and stored as text
      const picker = el("input") as HTMLInputElement;
      picker.type = "file";
      picker.accept = ".ics,text/calendar";
      picker.hidden = true;
      picker.onchange = () => {
        const file = picker.files?.[0];
        if (file) run(async () => save("set_feed_file", { ics: await file.text() }));
      };
      const button = (text: string, click: () => unknown) => {
        const b = keyed(`${f.source}:${text}`, text, click);
        b.type = "button";
        b.setAttribute("aria-label", `${text}: ${name}`);
        row.append(b);
      };
      const row = el("div", "", "row");
      row.append(input, saveButton, picker);
      button("Upload .ics", () => picker.click());
      if (f.source === "google") {
        // the fetcher opens the browser and waits for the sign-in to finish there
        button(f.account ? "Sign in again" : "Sign in with Google", () => {
          status.textContent = "Waiting for the sign-in in your browser…";
          run(() => invoke("connect_google").finally(loadFeeds));
        });
      }
      if (f.set) button("Disconnect", () => set(""));
      form.append(el("h3", name), row, status);
      return form;
    }),
  );
}

// "Sync now" says how it went: the per-feed lines above have the detail
const syncButton = $<HTMLButtonElement>("sync");

function showSyncResult(feeds: Feed[]) {
  const connected = feeds.filter((f) => f.set);
  const failed = connected.filter((f) => f.status?.error).map((f) => sourceNames[f.source]);
  const latest = connected.map((f) => f.status?.at ?? "").sort().at(-1);
  const result = $("sync-result");
  result.className = failed.length ? "late" : connected.length ? "ok" : "quiet";
  result.textContent = failed.length
    ? `${failed.join(" and ")} did not sync. See above.`
    : latest
      ? `✓ Synced at ${clock(latest)}.`
      : "Nothing to sync yet. Connect a feed above.";
}

// a later automatic sync redraws the line, so it never contradicts the feeds above it
async function refreshSyncResult() {
  if ($("sync-result").textContent && !syncButton.disabled) showSyncResult(await invoke<Feed[]>("feeds"));
}

syncButton.onclick = () =>
  run(async () => {
    const result = $("sync-result");
    result.className = "quiet";
    result.textContent = "Syncing…";
    syncButton.disabled = true;
    try {
      await invoke("sync_now");
      showSyncResult(await invoke<Feed[]>("feeds"));
    } catch (e) {
      result.textContent = "";
      throw e;
    } finally {
      syncButton.disabled = false;
    }
  });

// ---- Study Pet's history, brought in once (src-tauri/src/import.rs) ----

type Brought = { at: string; days: number; tasks: number; answers: number; mixed: number; unread: Record<string, number> };
const unreadNames: Record<string, string> = {
  app_span: "times in an app",
  activity_span: "times on a page",
  audio_span: "times with sound",
  mode_declaration: "“Right now I'm …”",
  session: "old timer entries",
};
async function showBrought(done: Brought | null) {
  $("bring").hidden = done !== null;
  if (!done) return;
  const when = new Date(done.at).toLocaleDateString([], { month: "long", day: "numeric" });
  const missing = (await invoke<Feed[]>("feeds").catch(() => [])).filter((f) => !f.set).map((f) => sourceNames[f.source]);
  const unread = Object.entries(done.unread);
  $("bring-result").className = "";
  $("bring-result").textContent =
    `Brought in on ${when}: ${plural(done.days, "day")}, ${plural(done.tasks, "new task")} and ${plural(done.answers, "new answer")}.` +
    (done.mixed ? ` Not taken over: ${plural(done.mixed, "answer")} about sites with all kinds of pages, such as GitHub. Your old days keep them; from now on each page there is looked at by itself.` : "") +
    (unread.length ? ` Left out, because the time in them could not be read: ${unread.map(([table, n]) => `${unreadNames[table]} (${n})`).join(", ")}.` : "") +
    (missing.length ? ` Connect ${missing.join(" and ")} again under Imports: Study Pet's addresses and sign-in stay with Study Pet.` : "");
}
const sure = (ask: boolean) => {
  $("bring-ask").hidden = ask;
  $("bring-sure").hidden = !ask;
  $(ask ? "bring-yes" : "bring-ask").focus();
};
$("bring-ask").onclick = () => {
  $("bring-result").textContent = "";
  sure(true);
};
$("bring-no").onclick = () => sure(false);
$("bring-yes").onclick = async () => {
  const result = $("bring-result");
  $("bring").hidden = true;
  result.className = "quiet";
  result.textContent = "Bringing it in. This can take a minute…";
  result.focus(); // the buttons are gone
  try {
    await showBrought(await invoke<Brought | null>("study_pet", { bring: true }));
    run(() => Promise.all([loadSounds(), loadKeeper()]));
    await reload(); // the days to count again, and what follows from them
  } catch (e) {
    $("bring").hidden = false;
    sure(false);
    result.className = "late";
    result.textContent = `${e}`;
  }
};
const loadBrought = () => run(async () => showBrought(await invoke<Brought | null>("study_pet", { bring: false })));
loadBrought();

// ---- courses: which imported courses show on the task list ----

async function loadCourses() {
  const courses = await invoke<Course[]>("list_courses");
  $("courses").hidden = !courses.length;
  redraw(
    $("course-list"),
    courses.map((c) => {
      const li = el("li");
      const label = el("label", "", "tick");
      const box = el("input") as HTMLInputElement;
      box.type = "checkbox";
      box.dataset.key = c.course;
      box.checked = !c.hidden;
      box.onchange = () =>
        run(async () => {
          await invoke("set_course", { course: c.course, shown: box.checked });
          await Promise.all([loadTasks(), loadCourses()]);
        });
      label.append(box, el("span", c.course));
      li.append(label, el("span", plural(c.open, "open assignment"), "quiet"));
      return li;
    }),
  );
}

threshold.onchange = () => {
  if (threshold.reportValidity())
    run(() => invoke("set_streak_threshold", { minutes: threshold.valueAsNumber }));
};

const sounds = $<HTMLInputElement>("sounds");
sounds.onchange = () => run(() => invoke("sounds", { on: sounds.checked }));
const loadSounds = async () => {
  sounds.checked = await invoke<boolean>("sounds");
};
run(loadSounds);

// A-5: null where the app cannot stay on, such as a dev build (src-tauri/src/launch.rs)
const stayOn = $<HTMLInputElement>("stay-on");
async function loadStayOn() {
  const on = await invoke<boolean | null>("stay_on");
  stayOn.checked = on === true;
  stayOn.disabled = on === null;
  if (on === null) $("stay-on-line").textContent = "Not available in this copy: open Pet Agent from the Applications folder.";
}
stayOn.onchange = () => run(() => invoke("stay_on", { set: stayOn.checked }).finally(loadStayOn));
run(loadStayOn);

// the user's own word on the mode, which beats every rule in src-tauri/src/rules/labels.rs
const mode = $<HTMLSelectElement>("mode");
mode.onchange = () => run(() => invoke("declared_mode", { set: mode.value }));
// it ends by itself at midnight
const loadMode = async () => {
  mode.value = (await invoke<string | null>("declared_mode")) ?? "";
};
run(loadMode);

// PR-2: apps and sites the pet could not place (label_day in rules/labels.rs), and the answers it keeps
type Rule = { key: string; name: string; mode: string };
const MODES = ["study", "work", "relax", "life", "private"];
function showLearned(rules: Rule[]) {
  const rows = rules.map((r) => {
    const li = el("li");
    const forget = keyed(r.key, "Forget", () => run(async () => showLearned(await invoke<Rule[]>("learned", { key: r.key, mode: "" }))));
    forget.setAttribute("aria-label", `Forget: ${r.name} is ${capital(r.mode)}`);
    li.append(el("span", `${r.name}: ${capital(r.mode)}`), forget);
    return li;
  });
  redraw($("learned"), rows.length ? rows : [el("li", "Nothing yet.", "empty")]);
  learnedCount = plural(rules.length, "answer");
  showCount();
}

// L-2: the user's word about single pages. Mirrors all_fixes() in src-tauri/src/modes.rs
type Fix = { id: number; title: string; site: string; mode: string };
let [learnedCount, fixCount] = ["", ""];
const showCount = () => ($("learned-count").textContent = [learnedCount, fixCount].filter(Boolean).join(", "));
function showFixes(fixes: Fix[]) {
  fill("fixes", fixes, () =>
    fixes.length
      ? fixes.map((f) => {
          const li = el("li");
          const name = f.title || f.site;
          const forget = keyed(String(f.id), "Forget", () =>
            run(async () => {
              showFixes(await invoke<Fix[]>("fixes", { forget: f.id }));
              await reload();
            }),
          );
          forget.setAttribute("aria-label", `Forget: ${name} is ${capital(f.mode)}`);
          li.append(el("span", `${name}: ${capital(f.mode)}`), forget);
          return li;
        })
      : [el("li", "Nothing yet.", "empty")],
  );
  fixCount = fixes.length ? plural(fixes.length, "page") : "";
  showCount();
}

// L-1: today's pages, each with the four modes, so a wrong label is one click. Mirrors Page in src-tauri/src/modes.rs
type Page = { id: number; title: string; site: string; mode: string | null; source: string | null; seconds: number };
const PAGES_SHOWN = 5;
let allPages = false;
/** Where a page's label comes from: with the mode's name beside it, for everyone who cannot see which button is lit. */
const because = (p: Page) =>
  !p.mode ? "Unknown" : `${capital(p.mode)}${p.source === "fixed" ? ", you said" : p.source === "guess" ? ", a guess" : ""}`;
async function loadPages() {
  const [all, fixes] = await Promise.all([invoke<Page[]>("pages_today"), invoke<Fix[]>("fixes")]);
  showFixes(fixes);
  $("pages").hidden = !all.length;
  const few = allPages ? all : all.slice(0, PAGES_SHOWN);
  const shown = few.map((p) => ({ ...p, seconds: 60 * Math.floor(p.seconds / 60) })); // so the list is not drawn again each time
  fill("page-list", [shown, all.length], () => {
    const rows = shown.map((p) => {
      const li = el("li");
      const name = p.title || p.site;
      const buttons = el("span", "", "row");
      for (const mode of MODES.slice(0, 4)) {
        const b = keyed(`${p.id}:${mode}`, capital(mode), () =>
          run(async () => {
            await invoke("fix_page", { span: p.id, title: p.title, site: p.site, mode }).finally(loadPages); // refused: as it is now
            await reload(); // the rest of the day follows
          }),
        );
        b.ariaPressed = String(p.mode === mode);
        b.setAttribute("aria-label", `${capital(mode)}: ${name}`);
        buttons.append(b);
      }
      const text = el("div", "", "what");
      text.append(el("p", name), el("p", `${p.site} · ${duration(p.seconds / 60)} · ${because(p)}`, "quiet"));
      li.append(text, buttons);
      return li;
    });
    if (all.length > PAGES_SHOWN) {
      const li = el("li");
      li.append(
        keyed("more", allPages ? "Show fewer" : `+${all.length - PAGES_SHOWN} more`, () => {
          allPages = !allPages;
          run(loadPages);
        }),
      );
      rows.push(li);
    }
    return rows;
  });
}
run(async () => {
  $("model").textContent = `Guesses about pages. ${await invoke<string>("model_status")}`;
});

async function loadAsks() {
  showLearned(await invoke<Rule[]>("learned")); // a card may have been answered
  const { unknown } = await invoke<{ unknown: { key: string; name: string; seconds: number }[] }>("modes_day");
  // and the questions of an earlier day that still wait in the notch, each app or site once
  const asks: { key: string; name: string; seconds?: number }[] = [
    ...unknown,
    ...pages.filter((c) => c.key && !unknown.some((u) => u.key === c.key)).map((c) => ({ key: c.key, name: c.title })),
  ];
  const single = pages.filter((c) => !c.key); // about one page, so never Private: that is for a whole site
  $("ask").hidden = !asks.length && !single.length;
  fill("ask-list", [asks, single], () => [
    ...single.map((c) => {
      const li = el("li");
      const buttons = el("span", "", "row");
      for (const { answer, text } of c.buttons) {
        const b = keyed(`${c.id}:${answer}`, text, () =>
          run(async () => {
            await answerCard(c, answer).finally(loadCards);
            await reload(); // not after a refusal: it would take the words about it away
          }),
          answer === c.guess ? "guess" : "",
        );
        b.setAttribute("aria-label", `${text}: ${c.title}`);
        buttons.append(b);
      }
      li.append(el("span", c.title), el("p", c.sub, "quiet"), buttons);
      return li;
    }),
    ...asks.map((u) => {
      const li = el("li");
      const buttons = el("span", "", "row");
      for (const mode of MODES) {
        const b = keyed(`${u.key}:${mode}`, capital(mode), () =>
          run(async () => {
            showLearned(await invoke<Rule[]>("learned", { key: u.key, name: u.name, mode }));
            pages = pages.filter((c) => c.key !== u.key); // its card goes too, a moment later
            await loadAsks();
          }),
        );
        b.setAttribute("aria-label", `${capital(mode)}: ${u.name}`);
        buttons.append(b);
      }
      li.append(el("span", u.seconds === undefined ? u.name : `${u.name} · ${duration(u.seconds / 60)} today`), buttons);
      return li;
    }),
  ]);
}

// the focus keeper's settings (keeper in src-tauri/src/modes.rs)
type Keeper = { personality: string; block: boolean; break_after: number };
const personality = $<HTMLSelectElement>("personality");
const blockDrift = $<HTMLInputElement>("block");
const breakAfter = $<HTMLInputElement>("break-after");
const showKeeper = (k: Keeper) => {
  personality.value = k.personality;
  blockDrift.checked = k.block;
  if (document.activeElement !== breakAfter) breakAfter.value = String(k.break_after);
};
personality.onchange = () => run(async () => showKeeper(await invoke<Keeper>("keeper", { personality: personality.value })));
blockDrift.onchange = () => run(async () => showKeeper(await invoke<Keeper>("keeper", { block: blockDrift.checked })));
breakAfter.onchange = () => {
  if (breakAfter.reportValidity())
    run(async () => showKeeper(await invoke<Keeper>("keeper", { breakAfter: breakAfter.valueAsNumber })));
};
const loadKeeper = async () => showKeeper(await invoke<Keeper>("keeper"));
run(loadKeeper);

// PR-10: macOS is only ever made to ask from this button, which sits under the explanation
async function loadAccessibility(ask = false) {
  const allowed = await invoke<boolean>("accessibility", { ask });
  $("ax-status").textContent = allowed ? "allowed" : "not allowed";
  $("ax-ask").hidden = allowed;
}
$("ax-ask").onclick = () => run(() => loadAccessibility(true));
// the answer is given in System Settings, so look again when the panel comes back to the front
window.addEventListener("focus", () => run(loadAccessibility));
run(loadAccessibility);

// ---- the day: the streak, and one day as Day and Wrap up both show it ----

for (const place of document.querySelectorAll(".recap"))
  place.append($<HTMLTemplateElement>("recap").content.cloneNode(true));

// Mirrors label_day() in src-tauri/src/rules/labels.rs, after name_sites() in src-tauri/src/modes.rs
type ModeDay = { spans: Span[]; totals: Record<string, number>; usage: { name: string; seconds: number }[] };
const MODE_ORDER = ["study", "work", "relax", "life", "private", "unknown"];

/** R-3 to R-5, in Day or Wrap up: the total, one bar of the day's modes, the timeline, and one total per app and site.
 *  The bar and the timeline are only looked at; the key and the lanes say the same in words. */
function drawDay(view: string, minutes: number, day: ModeDay) {
  const part = (name: string) => document.querySelector<HTMLElement>(`#${view} .recap .${name}`)!;
  const all = Math.floor(minutes);
  part("total").replaceChildren(el("strong", all < 60 ? `${all}m` : `${Math.floor(all / 60)}h ${all % 60}m`), " of study and work");

  const modes = MODE_ORDER.filter((m) => day.totals[m]);
  part("bar").hidden = !modes.length;
  part("bar").replaceChildren(
    ...modes.map((m) => {
      const piece = el("span", "", `mode-${m}`);
      piece.style.flexGrow = String(day.totals[m]);
      return piece;
    }),
  );
  part("key").replaceChildren(
    ...modes.map((m) => {
      const li = el("li", `${capital(m)} `, `mode-${m}`);
      li.append(el("span", duration(day.totals[m] / 60)));
      return li;
    }),
  );
  if (!modes.length)
    part("key").append(el("li", view === "day" ? "Nothing noted yet. The pet counts study and work time by itself." : "Nothing noted.", "empty"));
  for (const section of document.querySelectorAll<HTMLElement>(`#${view} .noted`)) section.hidden = !modes.length;
  if (!modes.length) return;

  const { from, to, hours } = axis(day.spans);
  const percent = (secs: number) => `${(100 * secs) / (to - from)}%`;
  part("hours").replaceChildren(
    ...hours.map((h) => {
      const hour = el("span", new Date(h * 1000).toLocaleTimeString([], { hour: "numeric" }));
      hour.style.left = percent(h - from);
      return hour;
    }),
  );
  part("lanes").replaceChildren(
    ...modes.map((m) => {
      const li = el("li", "", `mode-${m}`);
      const track = el("span", "", "track");
      track.ariaHidden = "true";
      const times = day.spans
        .filter((s) => (s.mode ?? "unknown") === m)
        .map((s) => {
          const words = `${clock(s.start * 1000)} to ${clock(s.end * 1000)}`;
          const piece = el("i");
          piece.style.left = percent(s.start - from);
          piece.style.width = percent(s.end - s.start);
          piece.title = `${capital(m)}, ${words}`;
          track.append(piece);
          return words;
        });
      li.append(el("span", capital(m)), track, el("span", `: ${times.join(", ")}`, "spoken"));
      return li;
    }),
  );

  // under a minute is a glance, and a long tail of them hides the day
  const usage = day.usage.filter((u) => u.seconds >= 60);
  part("usage").replaceChildren(
    ...usage.map((u) => {
      const li = el("li");
      li.append(el("span", u.name), el("span", duration(u.seconds / 60)));
      return li;
    }),
  );
  if (!usage.length) part("usage").append(el("li", "Nothing for a whole minute.", "empty"));
}

// R-2: the day Wrap up shows, "YYYY-MM-DD"; null is today
let recapDay: string | null = null;
// asks for the streak again, whose answer redraws the whole day (loadDay). That also happens once a minute
const reload = () => run(() => invoke("streak"));
$("refresh").onclick = reload;
function pickDay(date: string | null) {
  recapDay = date;
  return reload();
}
$("back-today").onclick = () => {
  $("heat").querySelector<HTMLElement>("button:last-child")?.focus(); // this button goes
  pickDay(null);
};

// R-1: about four months of days, a column per week from Monday, shaded by hours of study and work
const HEAT_WEEKS = 18;
const heatLevel = (minutes: number) => (minutes <= 0 ? 0 : minutes < 60 ? 1 : minutes < 120 ? 2 : minutes < 240 ? 3 : 4);

function showHeatmap(day: Day) {
  // noon avoids daylight-saving edges when stepping by day
  const today = new Date(`${day.today}T12:00:00`);
  const d = new Date(today);
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7) - 7 * (HEAT_WEEKS - 1)); // the Monday 17 weeks back
  const cells: HTMLElement[] = [];
  for (; d <= today; d.setDate(d.getDate() + 1)) {
    const date = d.toLocaleDateString("en-CA"); // "YYYY-MM-DD"
    const minutes = day.minutes[date] ?? 0;
    const mode = day.modes[date] ?? "study";
    const label = `${d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" })}: ${
      minutes ? `${duration(minutes)}, mostly ${mode}` : "nothing recorded"
    }`;
    // blue for a day of mostly Study, orange for mostly Work (panel.css)
    const cell = keyed(date, "", () => pickDay(date === day.today ? null : date), `l${heatLevel(minutes)} ${mode}`);
    const picked = date === (recapDay ?? day.today);
    cell.title = label;
    cell.setAttribute("aria-label", label);
    cell.setAttribute("aria-pressed", String(picked));
    cell.tabIndex = picked ? 0 : -1; // one stop for Tab; the arrow keys go from day to day
    cells.push(cell);
  }
  redraw($("heat"), cells);
}
$("heat").onkeydown = (e) => {
  const step = { ArrowUp: -1, ArrowDown: 1, ArrowLeft: -7, ArrowRight: 7 }[e.key];
  if (!step) return;
  e.preventDefault(); // not the view's scrolling
  const cells = [...$("heat").children] as HTMLElement[];
  cells[cells.indexOf(e.target as HTMLElement) + step]?.focus();
};

async function loadDay(streak: StreakState) {
  const day = await invoke<Day>("day");
  const now = day.minutes[day.today] ?? 0;

  const left = Math.ceil(streak.threshold - now);
  const goal = streak.today_counted ? "Today counts toward your streak." : `${plural(left, "more minute")} and today counts.`;
  $("streak-days").textContent = String(streak.days);
  // the ones the pet wears
  const stars = [7, 30, 100].filter((m) => streak.days >= m);
  $("streak-stars").replaceChildren(...(stars.length ? [el("span", "★".repeat(stars.length)), el("span", `past ${stars.at(-1)} days`, "spoken")] : []));
  $("streak-stars").firstElementChild?.setAttribute("aria-hidden", "true");
  const progress = $<HTMLProgressElement>("streak-progress");
  progress.max = streak.threshold;
  progress.value = Math.min(now, streak.threshold);
  $("streak-line").textContent = `${goal} ${plural(streak.freezes_left, "freeze")} left this month.`;

  $("day-title").textContent = dayName(day.today);
  const today = await invoke<ModeDay>("modes_day");
  drawDay("day", now, today);
  const picked = recapDay; // another may be picked while this one loads
  drawDay("wrapup", picked ? (day.minutes[picked] ?? 0) : now, picked ? await invoke<ModeDay>("modes_day", { day: picked }) : today);
  $("recap-title").textContent = picked ? dayName(picked) : "Today";
  $("back-today").hidden = !picked;
  // PR-11: only that sound was on
  const audio = await invoke<number>("audio_time", { day: picked });
  $("audio").textContent = audio >= 60 ? `Sound on for ${duration(audio / 60)}.` : "";
  showHeatmap(day);

  await loadCards();
  await loadAsks();
  await loadPages();
}

// "I'm on a break" on a drift card (break_until in src-tauri/src/rules/pet.rs)
$("end-break").onclick = () => {
  $("day").focus(); // the button goes
  run(() => invoke("end_break"));
};

// Rust sends "tasks" after every feed sync, whether it ran on the half hour or from Settings
const loadImports = () => Promise.all([loadTasks(), loadEvents(), loadFeeds(), loadStale(), loadCourses()]);
run(loadImports);
let shownDay = new Date().toDateString();
run(() =>
  listen("tasks", () => {
    run(loadImports);
    run(refreshSyncResult);
    if ($("bring").hidden) loadBrought(); // a feed may be connected by now
  }),
);
run(() => listen<number>("task", (e) => run(() => showTask(e.payload))));
// Rust sends "pet" whenever a card opens, shrinks, is answered or goes
run(async () => {
  await listen<{ on_break: boolean }>("pet", (e) => {
    $("break").hidden = !e.payload.on_break;
    loadCards().catch(console.error);
  });
  await invoke("pet"); // sends that event
});
run(loadCards);
run(() =>
  onStreak((s) => {
    if (document.activeElement !== threshold) threshold.value = String(s.threshold);
    run(() => loadDay(s));
    // the streak arrives once a minute; the first one of a new day redraws what "today" means
    const day = new Date().toDateString();
    if (day !== shownDay) {
      shownDay = day;
      run(loadImports);
      run(loadMode);
    }
  }),
);
