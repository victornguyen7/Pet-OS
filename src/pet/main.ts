import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { onStreak } from "../streak";

// The strip in the notch, and the pet in the middle of the screen: two windows, one page. Rust decides what
// the pet looks like, what it says and where it is; this only draws it.

// Mirrors Look in src-tauri/src/rules/pet.rs
type Look = {
  pose: "idle" | "watching" | "relaxing" | "nudging" | "happy";
  headphones: boolean;
  glance: boolean; // it leans over for a moment
  middle: boolean; // in the middle of the screen, not in the notch
  urgent: boolean; // the warm light
  text: string; // empty: it says nothing
};
const POSES = { idle: "resting", watching: "watching", relaxing: "lying down", nudging: "nudging you", happy: "happy" };

const $ = (id: string) => document.getElementById(id)!;
const [shape, line, pet, ring] = [$("shape"), $("line"), $("pet"), $("ring")];
const inNotch = getCurrentWindow().label === "notch";
document.body.className = inNotch ? "notch" : "drift";
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

let glanced = false;
let said = "";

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

  if (!inNotch) line.textContent = look.text;
  else if (look.text !== said || look.middle) {
    said = look.middle ? "" : look.text;
    place();
  }
}

// ---- The black shape in the notch. Its window is exactly as big, so clicks beside it reach the app below:
// it grows before the shape does, and shrinks after it ----

const WIDTH = 300; // with a line; as `#line` in pet.css
const CLOSING = 240; // ms: the shape is back up by then
let turn = 0;

async function place() {
  const mine = ++turn;
  const open = !!said;
  const wasOpen = shape.classList.contains("open");
  if (open) line.textContent = said;
  else if (wasOpen) {
    shape.classList.remove("open");
    await wait(CLOSING);
    if (mine !== turn) return; // something new to say came meanwhile
    line.textContent = "";
  }
  // the numbers are the black shape's, and how far down the camera reaches (notch.rs)
  const size = { width: open ? WIDTH : 0, below: open ? line.offsetHeight + 26 : 0 };
  const at = await invoke<{ width: number; height: number; camera: number }>("place_notch", size);
  if (mine !== turn) return;
  const name = open ? "open" : "rest";
  shape.classList.toggle("still", open === wasOpen); // another line, or another screen: nothing to animate
  shape.style.setProperty(`--${name}-w`, `${at.width}px`);
  shape.style.setProperty(`--${name}-h`, `${at.height}px`);
  shape.style.setProperty("--camera", `${at.camera}px`);
  shape.offsetHeight; // the new size counts from here on
  shape.classList.remove("still");
  shape.classList.toggle("open", open);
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
