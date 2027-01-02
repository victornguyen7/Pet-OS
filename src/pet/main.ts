import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { answerCard, type Card } from "../card";
import { onStreak } from "../streak";

// The strip in the notch, and in the middle of the screen a card and the pet: three windows, one page. Rust
// decides what the pet looks like, what it says and where it is; this only draws it.

// Mirrors Look in src-tauri/src/rules/pet.rs
type Look = {
  pose: "idle" | "watching" | "relaxing" | "nudging" | "happy";
  headphones: boolean;
  glance: boolean; // it leans over for a moment
  middle: boolean; // in the middle of the screen with its card, not in the notch
  urgent: boolean; // the warm light
  text: string; // words without buttons; empty: none
  card: Card | null; // the open card; never with text
  waiting: number; // how many more cards there are
};
const POSES = { idle: "resting", watching: "watching", relaxing: "lying down", nudging: "nudging you", happy: "happy" };

const $ = (id: string) => document.getElementById(id)!;
const [shape, line, pet, ring] = [$("shape"), $("line"), $("pet"), $("ring")];
const where = getCurrentWindow().label; // "notch", or "drift" and "slime" in the middle
const inNotch = where === "notch";
document.body.className = where;
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

let glanced = false;
let says: Pick<Look, "text" | "card"> = { text: "", card: null };

function draw(look: Look) {
  // once it is called home, the pet in the middle only leaves; the notch has the new words
  shape.classList.toggle("gone", look.middle === inNotch);
  if (!inNotch && !look.middle) return;

  pet.className = look.pose + (look.headphones ? " headphones" : "") + (pet.classList.contains("waking") ? " waking" : "");
  pet.setAttribute("aria-label", `Pet: ${POSES[look.pose]}${look.headphones ? ", with headphones on" : ""}`);
  shape.classList.toggle("urgent", look.urgent);
  if (look.glance && !glanced && !calm())
    pet.animate([{ rotate: "0deg" }, { rotate: "-8deg" }, { rotate: "8deg" }, { rotate: "0deg" }], { duration: 900, iterations: 2 });
  glanced = look.glance;

  if (where === "drift" && look.card) fill(look.card);
  if (!inNotch) return;
  shape.classList.toggle("waiting", look.waiting > 0);
  $("count").textContent = look.waiting > 9 ? "9+" : String(look.waiting);
  const cards = `${look.waiting} ${look.waiting === 1 ? "card" : "cards"} waiting`;
  $("open").setAttribute("aria-label", look.waiting ? `Pet Agent: ${cards}, show the first` : "Pet Agent: open the app");
  const now = look.middle ? { text: "", card: null } : { text: look.text, card: look.card };
  if (JSON.stringify(now) !== JSON.stringify(says)) {
    says = now;
    place().catch(console.error);
  }
}

/** Puts a card's words and buttons on the page. They come from feeds and sites, so only ever as text. */
function fill(card: Card) {
  const box = $("card");
  box.className = card.kind;
  for (const part of ["top", "title", "sub", "left"] as const) $(part).textContent = card[part];
  $("sub").classList.toggle("late", card.late);
  $("rows").replaceChildren(
    ...card.rows.map(([name, due, late]) => {
      const li = document.createElement("li");
      li.classList.toggle("late", late);
      li.append(...[name, due].map((text) => Object.assign(document.createElement("span"), { textContent: text })));
      return li;
    }),
  );
  const buttons = $("buttons");
  buttons.inert = false;
  buttons.replaceChildren(
    ...card.buttons.map(({ answer, text }) => {
      const button = document.createElement("button");
      button.textContent = text;
      button.classList.toggle("guess", answer === card.guess); // #sub says it in words
      button.setAttribute("aria-describedby", "title"); // "Yes" alone does not say to what
      button.onclick = () => {
        buttons.inert = true; // the card goes when Rust has stored the answer
        answerCard(card, answer).catch((e) => {
          console.error(e);
          buttons.inert = false;
        });
      };
      return button;
    }),
  );
}

// ---- The black shape in the notch. Its window is exactly as big, so clicks beside it reach the app below:
// it grows before the shape does, and shrinks after it ----

const CLOSING = 240; // ms: the shape is back up by then
let turn = 0;

async function place() {
  const mine = ++turn;
  const { text, card } = says;
  const open = !!(text || card);
  const wasOpen = shape.classList.contains("open");
  if (!open && wasOpen) {
    $("buttons").inert = true;
    shape.classList.remove("open", "has-card");
    await wait(CLOSING);
    if (mine !== turn) return; // something new to say came meanwhile
  }
  line.textContent = text;
  if (card) fill(card);
  // as wide as pet.css makes it, also while it is still hidden. The numbers that come back are the black shape's,
  // and how far down the camera reaches (notch.rs)
  const box = card ? $("card") : line;
  const size = open ? { width: box.offsetWidth + (card ? 0 : 48), below: box.offsetHeight + (card ? 0 : 26) } : { width: 0, below: 0 };
  const at = await invoke<{ width: number; height: number; camera: number }>("place_notch", size);
  if (mine !== turn) return;
  const name = open ? "open" : "rest";
  shape.classList.toggle("still", open === wasOpen); // other words, or another screen: nothing to animate
  shape.style.setProperty(`--${name}-w`, `${at.width}px`);
  shape.style.setProperty(`--${name}-h`, `${at.height}px`);
  shape.style.setProperty("--camera", `${at.camera}px`);
  shape.offsetHeight; // the new size counts from here on
  shape.classList.remove("still");
  shape.classList.toggle("open", open);
  shape.classList.toggle("has-card", !!card);
}

// ---- Start ----

$("open").onclick = () => invoke("open_app");
document.oncontextmenu = () => false; // the web view's own menu only has "Reload"
setTimeout(() => pet.classList.remove("waking"), 2600); // the nap in pet.css, at launch only

// "screens": one was plugged in, taken away or changed. With none at all, the next one brings the strip back
if (inNotch) {
  await listen("screens", () => place().catch(console.error));
  place().catch(console.error);
}
await listen<Look>("pet", (e) => draw(e.payload));
await invoke("pet"); // sends that event

onStreak((s) => {
  // N-1: the ring fills toward the daily goal
  const percent = Math.min(100, Math.floor((100 * s.today_minutes) / s.threshold));
  ring.style.setProperty("--done", `${percent}%`);
  ring.setAttribute("aria-valuenow", String(percent));
  // the pet earns a star at each streak milestone
  pet.dataset.stars = "★".repeat([7, 30, 100].filter((m) => s.days >= m).length);
});
