// What the page does besides converting: the menu, the turning poster, the
// format table, the cuts and the list of requests. It works without the app.
import { packs, table } from "./lists.js";
import { ink, press } from "./look.js";
import { roll } from "./plates.js";

const $ = (s) => document.querySelector(s);
const $$ = (s) => [...document.querySelectorAll(s)];
const manifest = JSON.parse($("#manifest").textContent);
const still = matchMedia("(prefers-reduced-motion: reduce)");
const dark = matchMedia("(prefers-color-scheme: dark)");
const press_only = (buttons, on) => buttons.forEach((b) => b.setAttribute("aria-pressed", b === on));

/* ── Menu ── */
const menu = $(".menu-btn");
const open = (on) => menu.setAttribute("aria-expanded", on);
menu.onclick = () => open(menu.getAttribute("aria-expanded") !== "true");
$("#nav").onclick = () => open(false);
$(".mast").onkeydown = (e) => {
  if (e.key !== "Escape" || menu.getAttribute("aria-expanded") !== "true") return;
  open(false);
  menu.focus();
};

/* ── The poster turns over the popular pairs ── */
const pairs = $$("#pairs button");
if (pairs.length) {
  const [blue, red] = $$("#hero-plates .plate");
  const pause = $("#pause");
  let now = 0;
  let playing = !still.matches;
  let hover = false;
  const show = (i) => {
    if (i === now) return;
    now = i;
    const [from, to] = pairs[i].dataset.choose.split(" ");
    roll(blue, `.${from}`);
    setTimeout(() => roll(red, `.${to}`), still.matches ? 0 : 70);
    pairs.forEach((b, k) => b.classList.toggle("on", k === i));
  };
  pairs.forEach((b, i) => {
    b.onpointerenter = b.onfocus = () => {
      hover = true;
      show(i);
    };
    b.onpointerleave = b.onblur = () => (hover = false);
  });
  const paint = () => {
    pause.querySelector("use").setAttribute("href", playing ? "#i-pause" : "#i-play");
    pause.setAttribute("aria-label", playing ? "Pause the poster" : "Play the poster");
  };
  pause.onclick = () => {
    playing = !playing;
    paint();
  };
  paint();
  setInterval(() => {
    const away = document.hidden || document.body.dataset.view !== "start" || scrollY > innerHeight * 0.6;
    if (playing && !hover && !away) show((now + 1) % pairs.length);
  }, 3400);
}

/* ── I have, and I want ── */
const families = $("#families");
if (families) {
  const wants = $("#wants");
  const kinds = $$(".kind");
  let have = "heic";
  let want = "jpg";
  const name = (id) => (id === "bin" ? "the original" : `.${id}`);
  const hint = (id) => (id === have ? "The same format, made smaller." : (table[have].image && table[id].picture) || table[id].hint);
  const say = (id) => {
    $("#case-want").textContent = name(id);
    $("#case-tip").textContent = hint(id);
  };
  const choose = (id) => {
    want = id;
    press_only([...wants.children], wants.querySelector(`[data-x="${id}"]`));
    say(id);
    $("#case-go").dataset.choose = `${have} ${want}`;
  };
  families.onclick = (e) => {
    const kind = e.target.closest(".kind");
    if (!kind) return;
    have = kind.dataset.x;
    press_only(kinds, kind);
    $("#case-have").textContent = `.${have}`;
    $("#case-go").innerHTML = `<span>Choose .${have} files</span>`;
    const to = table[have].to.split(" ");
    wants.innerHTML = to
      .map((id) => `<button type="button"${table[id].rare ? ' class="rare"' : ""} data-x="${id}">${id === "bin" ? "the original file" : id}</button>`)
      .join("");
    choose(to.find((id) => id !== have));
  };
  wants.onclick = (e) => e.target.dataset.x && choose(e.target.dataset.x);
  wants.onpointerover = (e) => e.target.dataset.x && say(e.target.dataset.x);
  wants.onpointerleave = () => say(want);
}

/* ── How each format cuts a picture ── */
const [W, H] = [960, 720];
const TREES = { webp: [60, 15, 420], avif: [240, 15, 260], heic: [120, 15, 300] };
const memo = (f) => {
  const kept = new Map();
  return (key) => kept.get(key) ?? kept.set(key, f(key)).get(key);
};
const photo = memo(async (url) => {
  const res = await fetch(url);
  if (!res.ok) throw new Error(url);
  return res.blob();
});
const printed = memo(async (lite) => {
  const inks = [ink("--blue"), ink("--red")];
  return (await press("plates", await photo(manifest.cuts), { w: W, h: H, lite, inks }))[0];
});
const lines = memo(async (id) => {
  if (id === "jpg") {
    let d = "";
    for (let x = 30; x < W; x += 30) d += `M${x} 0V${H}`;
    for (let y = 30; y < H; y += 30) d += `M0 ${y}H${W}`;
    return [d];
  }
  if (id === "png") return [Array.from({ length: 72 }, (_, i) => `M0 ${i * 10 + 5}H${W}`).join(""), 4];
  if (id === "pdf") return [`M6 6H${W - 6}V${H - 6}H6Z`, 14];
  const [big, small, busy] = TREES[id];
  const cuts = await press("cuts", await photo(manifest.cuts), { w: W, h: H, big, small, busy });
  return [cuts.map(([x, y, w, h]) => `M${x} ${y}h${w}v${h}`).join("")];
});

async function cut(box, id) {
  const [d, thick] = await lines(id);
  if (box.dataset.cut !== id) return;
  const lite = !dark.matches;
  if (box.dataset.lite !== String(lite)) {
    const canvas = Object.assign(document.createElement("canvas"), { width: W, height: H });
    canvas.getContext("2d").drawImage(await printed(lite), 0, 0);
    box.querySelector("canvas")?.remove();
    box.prepend(canvas);
    box.dataset.lite = lite;
  }
  const old = box.querySelector("svg");
  const fresh = old && !still.matches ? ' class="fresh"' : "";
  old?.remove();
  const width = thick ? ` style="stroke-width:${thick}"` : "";
  box.insertAdjacentHTML(
    "beforeend",
    `<svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" aria-hidden="true"${fresh}><path d="${d}"${width}/></svg>`,
  );
}

const boxes = $$("[data-cut]");
const draw = (box) => cut(box, box.dataset.cut).catch(() => {});
if (boxes.length) {
  const near = new IntersectionObserver(
    (seen) => {
      for (const { isIntersecting, target } of seen) {
        if (!isIntersecting) continue;
        near.unobserve(target);
        target.near = true;
        draw(target);
      }
    },
    { rootMargin: "600px" },
  );
  boxes.forEach((box) => near.observe(box));
  dark.addEventListener("change", () => boxes.filter((b) => b.near).forEach(draw));
}
const types = $("#cuts-types");
if (types) {
  types.onclick = (e) => {
    const { x, how, best } = e.target.dataset;
    if (!x) return;
    press_only([...types.children], e.target);
    $("#cuts-note").innerHTML = `${how} <b>${best}</b>`;
    const box = $("#cuts-pic");
    box.dataset.cut = x;
    draw(box);
  };
}

/* ── Privacy: online or not, and every request ── */
const whole = Object.values(manifest.engines).flatMap((e) => [e.js, e.wasm]);

/** Whether the browser really holds all that converting needs. */
async function kept() {
  try {
    return (await Promise.all(whole.map((url) => caches.match(url)))).every(Boolean);
  } catch {
    return false;
  }
}
async function net() {
  const on = navigator.onLine;
  $("#privacy").dataset.net = on ? "online" : "offline";
  const all = await kept();
  $("#wire-live").textContent = on
    ? all
      ? "You’re online now. Turn off your Wi-Fi and this poster changes. The converter carries on."
      : "You’re online now. The converter is still being saved on this device. After that it works without a connection too."
    : all
      ? "You’re offline. Add a file and convert it: everything it needs is already here."
      : "You’re offline. The parts of the converter that are already on this device still work.";
}
addEventListener("online", net);
addEventListener("offline", net);

const size = (n) => (n < 1000 ? `${n} B` : n < 1e6 ? `${(n / 1e3).toFixed(n < 1e4 ? 1 : 0)} KB` : `${(n / 1e6).toFixed(1)} MB`);
const parts = new Map([manifest.worker, manifest.port].map((url) => [url, "workers"]));
for (const [name, e] of Object.entries(manifest.engines)) parts.set(e.js, name).set(e.wasm, name);
for (const [name, url] of Object.entries(packs)) parts.set(url, `font ${name}`);
const WHAT = [
  [/\.woff2$/, "Lettering"],
  [/\.css$/, "Page style"],
  [/\/a\/app-/, "The page"],
  [/\/a\/sample-/, "A sample file"],
  [/\/a\/cuts-/, "The photo of the beach huts"],
  [/\.(js|wasm)$/, "The page"],
  [/\.(png|svg|webmanifest)$/, "Icon"],
];
const what = (path) => (parts.has(path) ? "Part of the converter" : (WHAT.find(([test]) => test.test(path))?.[1] ?? "Something else"));

/** Everything asked for, by this page and by its workers: when, and how big. */
const asked = [];
let since = Infinity;
let due = false;
// The list has a typeface of its own, which can wait until someone comes near.
let near = false;
function count() {
  due = false;
  const rows = new Map();
  let others = 0;
  const used = new Set();
  for (const [url, at, bytes] of asked) {
    const { origin, pathname } = new URL(url);
    const path = origin === location.origin ? pathname : url;
    const row = rows.get(path) ?? { bytes: 0 };
    row.bytes = Math.max(row.bytes, bytes);
    rows.set(path, row);
    if (at < since) continue;
    if (parts.has(path)) used.add(parts.get(path));
    else others++;
  }
  if (near) $("#log").replaceChildren(
    ...[...rows].map(([path, { bytes }], i) => {
      const tr = document.createElement("tr");
      const name = path.split("/").pop() || "index.html";
      const cells = [name, i ? what(path) : "This page", bytes ? size(bytes) : ""];
      cells.forEach((text) => (tr.insertCell().textContent = text));
      return tr;
    }),
  );
  $("#log-parts").textContent = used.size
    ? `Converter parts fetched since you added a file: ${[...used].join(", ")}.`
    : "No converter parts fetched since you added a file.";
  $("#log-n").textContent = others;
}
function add(list) {
  asked.push(...list);
  if (due) return;
  due = true;
  setTimeout(count, 200);
}
const entry = (e) => [e.name, performance.timeOrigin + e.startTime, e.decodedBodySize ?? 0];
add([entry(performance.getEntriesByType("navigation")[0])]);
new PerformanceObserver((list) => add(list.getEntries().filter((e) => /^https?:/.test(e.name)).map(entry))).observe({
  type: "resource",
  buffered: true,
});
addEventListener("fetched", (e) => add(e.detail));
addEventListener("added", () => {
  since = Math.min(since, Date.now());
  add([]);
});
addEventListener("cleared", () => {
  since = Infinity;
  add([]);
});
new IntersectionObserver(
  ([seen], watch) => {
    if (!seen.isIntersecting) return;
    near = true;
    watch.disconnect();
    add([]);
  },
  { rootMargin: "800px" },
).observe($(".log"));
net();
navigator.serviceWorker?.addEventListener("message", (e) => e.data?.kept && net());
