const { invoke } = window.__TAURI__.core;
const shape = document.getElementById("shape"), card = document.getElementById("card"), result = document.getElementById("result");
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
let turn = 0, idle;

async function rest() {
  const mine = ++turn;
  clearTimeout(idle);
  shape.classList.remove("open");
  card.inert = true;
  await wait(240); // the window shrinks only after the shape has
  if (mine !== turn) return;
  const [w, h] = await invoke("place", { width: 0, height: 0 });
  shape.style.setProperty("--rest-w", `${w + 96}px`);
  shape.style.setProperty("--rest-h", `${h + 2}px`);
  setTimeout(() => invoke("probe"), 300);
}

async function open() {
  const mine = ++turn;
  await invoke("place", { width: 560, height: 252 });
  if (mine !== turn) return;
  shape.classList.add("open");
  card.inert = false;
  clearTimeout(idle);
  idle = setTimeout(rest, 15000);
  setTimeout(() => invoke("probe"), 300);
}

async function check(what) {
  await wait(300); // give macOS time to switch apps, if it is going to
  const kept = await invoke("kept_focus", { what });
  result.textContent = `${what} clicked. ${kept ? "Your other app kept the keyboard." : "Problem: this took the keyboard."}`;
}

document.getElementById("strip").onclick = () => { open(); check("Notch"); };
document.getElementById("quit").onclick = () => invoke("quit");
for (const b of document.querySelectorAll("[data-name]")) b.onclick = () => { clearTimeout(idle); idle = setTimeout(rest, 15000); check(b.dataset.name); };

rest().then(() => wait(1500)).then(open).then(() => check("Nothing yet"));
