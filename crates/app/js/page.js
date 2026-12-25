// The page's half of the converter: it starts the app, and hands files to
// background workers, so that the page stays responsive, a batch uses several
// cores, and a crash or a stop only costs one worker. Each engine is fetched
// when a file first needs it, and compiled once for all of them.
import { draw_svg, quick_to_show } from "./pixels.js";
import { raw } from "./port.js";
import { can_listen, heard } from "./sound.js";

const manifest = JSON.parse(document.getElementById("manifest").textContent);
const HEAVY = new Set(["paper", "pages", "media"]);
const HEAVY_BYTES = 100e6;
const GROWN_BYTES = 256 * 2 ** 20;
const IDLE_MS = 30_000;

const pool = [];
const waiting = [];
const compiled = new Map();
/** What was stopped, for files that haven't reached a worker yet. */
const stopped = new Set();
let era = 0;
/** Where workers can't start, the same code runs on this thread. */
let inline = false;

/** Names of the engines this build has, the browser's own among them. */
export function have() {
  return [...Object.keys(manifest.engines), "browser", "canvas", ...(can_listen() ? ["listen"] : [])];
}

export function lanes() {
  if (inline) return 1;
  const memory = navigator.deviceMemory ?? 8;
  return Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 2) - 1, Math.ceil(memory / 2)));
}

function compile(name) {
  let module = compiled.get(name);
  if (!module) {
    const { wasm } = manifest.engines[name];
    module = WebAssembly.compileStreaming(fetch(wasm)).catch(() => {
      compiled.delete(name); // so that it can be tried again
      throw "missing";
    });
    module.catch(() => {});
    compiled.set(name, module);
  }
  return module;
}

/** Download and compile engines ahead of the files that need them. */
export function warm(names) {
  for (const name of names) if (manifest.engines[name]) compile(name);
}

function retire(slot) {
  clearTimeout(slot.idle);
  slot.worker.terminate();
  const i = pool.indexOf(slot);
  if (i >= 0) pool.splice(i, 1);
}

function drop(slot, reason) {
  retire(slot);
  const { task } = slot;
  slot.task = null;
  task?.reject(reason);
  next();
}

function settle(slot, how, value) {
  const { task } = slot;
  slot.task = null;
  // A worker's memory only ever grows, so a swollen one isn't kept.
  slot.idle = setTimeout(() => slot.size > GROWN_BYTES && retire(slot), IDLE_MS);
  task?.[how](value);
  next();
}

function spawn() {
  const worker = new Worker(manifest.worker, { type: "module" });
  const slot = { worker, task: null, has: new Set(), up: false, size: 0 };
  worker.onerror = (e) => {
    e.preventDefault?.();
    drop(slot, slot.up ? "crashed" : "unavailable");
  };
  worker.onmessage = ({ data: m }) => {
    slot.up = true;
    slot.size = m.memory ?? slot.size;
    if (m.step) slot.task?.hear?.(...m.step);
    else if (m.done) settle(slot, "resolve", m.done);
    else if (m.fault) settle(slot, "reject", m);
    else if (m.crash) drop(slot, "crashed");
  };
  pool.push(slot);
  return slot;
}

/** Start what can be started: one conversion a worker, and only one of the
 *  heavy kind at a time. */
function next() {
  for (let i = 0; i < waiting.length; ) {
    const task = waiting[i];
    if (task.heavy && pool.some((s) => s.task?.heavy)) {
      i++;
      continue;
    }
    let slot = pool.find((s) => !s.task);
    if (!slot && pool.length >= lanes()) return;
    try {
      slot ??= spawn();
    } catch {
      waiting.splice(i, 1);
      task.reject("unavailable");
      continue;
    }
    waiting.splice(i, 1);
    clearTimeout(slot.idle);
    slot.task = task;
    const engines = {};
    for (const [name, engine] of Object.entries(task.message.engines)) {
      if (slot.has.has(name)) continue;
      engines[name] = engine;
      slot.has.add(name);
    }
    slot.worker.postMessage({ ...task.message, engines });
  }
}

async function in_worker(id, message, heavy, hear) {
  return new Promise((resolve, reject) => {
    waiting.push({ id, message, heavy, hear, resolve, reject });
    next();
  });
}

async function on_page(message, hear) {
  const { perform } = await import(manifest.worker);
  const files = await Promise.all(message.files.map(async (f) => new Uint8Array(await f.arrayBuffer())));
  // Let the page show that it has started before it stops answering.
  await new Promise((ok) => setTimeout(ok, 0));
  try {
    return await perform({ ...message, files }, hear);
  } catch (e) {
    if (typeof e === "string") throw { fault: e, file: 0 };
    throw e?.fault ? e : "crashed";
  }
}

/** The first step of some files can only be taken on a page. */
async function drawn(file, about, hops, job) {
  if (hops[0]?.engine === "listen") {
    const sound = await heard(file);
    if (!sound) throw JSON.stringify({ fault: "Elsewhere", why: "Downmixed" });
    return { file: sound, about: { ...about, id: hops[0].to }, hops: hops.slice(1), notes: [] };
  }
  if (hops[0]?.engine !== "canvas") return { file, about, hops, notes: [] };
  const picture = await draw_svg(new Uint8Array(await file.arrayBuffer()), job.options.max_edge ?? 0);
  if (!picture) throw JSON.stringify({ fault: "Elsewhere", why: "DrawnByFallback" });
  const { width, height, data, notes } = picture;
  return {
    file: new Blob(raw(width, height, data, false)),
    about: { ...about, id: hops[0].to },
    hops: hops.slice(1),
    notes,
  };
}

/** Convert files along a route. Resolves to `{ files, reports }`. Rejects
 *  with `{ fault, file }`, "crashed", "missing" or "cancelled". */
export async function run(task, hear) {
  const { id, route, job } = task;
  const files = [];
  const about = [];
  const each = [];
  const reports = [];
  const mine = era;
  stopped.delete(id);
  for (const [i, file] of task.files.entries()) {
    try {
      const start = await drawn(file, task.about[i], route.each[i], job);
      files.push(start.file);
      about.push(start.about);
      each.push(start.hops);
      if (start.notes.length) reports.push({ notes: start.notes });
    } catch (e) {
      throw typeof e === "string" ? { fault: e, file: i } : "crashed";
    }
  }
  const hops = [...each.flat(), ...(route.all ? [route.all] : [])];
  const need = [...new Set(hops.map((h) => h.engine))].filter((n) => manifest.engines[n]);
  const engines = {};
  await Promise.all(need.map(async (n) => (engines[n] = { js: manifest.engines[n].js, module: await compile(n) })));
  const heavy = need.some((n) => HEAVY.has(n)) || files.reduce((n, f) => n + f.size, 0) > HEAVY_BYTES;

  const packs = {};
  for (;;) {
    if (mine !== era || stopped.has(id)) throw "cancelled";
    const message = { files, about, route: { each, all: route.all }, job, engines, packs };
    try {
      const done = inline ? await on_page(message, hear) : await in_worker(id, message, heavy, hear);
      return { files: done.files, reports: [...reports, ...done.reports] };
    } catch (e) {
      if (e === "unavailable" && !inline) {
        inline = true;
        continue;
      }
      // Fonts and the like come once a file turns out to need them.
      const wanted = e?.fault ? (JSON.parse(e.fault).packs ?? []) : [];
      const news = wanted.filter((n) => manifest.packs[n] && !packs[n]);
      if (!news.length) throw e;
      await Promise.all(news.map(async (n) => (packs[n] = await fetched(manifest.packs[n].url))));
    }
  }
}

async function fetched(url) {
  try {
    const res = await fetch(url);
    if (res.ok) return await res.arrayBuffer();
  } catch {
    // Said below.
  }
  throw "missing";
}

/** Stop one conversion, or all of them. */
export function cancel(id) {
  if (id === undefined) era++;
  else stopped.add(id);
  const ours = (task) => id === undefined || task.id === id;
  for (const task of waiting.filter(ours)) {
    waiting.splice(waiting.indexOf(task), 1);
    task.reject("cancelled");
  }
  for (const slot of [...pool]) {
    if (slot.task && ours(slot.task)) drop(slot, "cancelled");
  }
}

/** Every file in a drop, looking inside folders. Entries have to be taken
 *  before the first await: the DataTransfer is emptied after the event. */
export async function dropped(transfer) {
  const roots = [...transfer.items]
    .filter((i) => i.kind === "file")
    .map((i) => ({ entry: i.webkitGetAsEntry?.(), file: i.getAsFile() }));
  const files = [];
  const walk = async (entry) => {
    if (entry.isFile) {
      if (entry.name.startsWith(".")) return;
      files.push(await new Promise((ok, no) => entry.file(ok, no)));
      return;
    }
    const reader = entry.createReader();
    for (;;) {
      // Directories are read in chunks until one comes back empty.
      const batch = await new Promise((ok, no) => reader.readEntries(ok, no));
      if (!batch.length) break;
      for (const child of batch) await walk(child).catch(() => {});
    }
  };
  for (const { entry, file } of roots) {
    if (entry?.isDirectory) await walk(entry).catch(() => {});
    else if (file) files.push(file);
  }
  return files;
}

/** Keep the app on this device so that it opens without a connection. The
 *  engines follow one by one while the page is idle. */
export async function keep_offline() {
  const sw = navigator.serviceWorker;
  try {
    if (sw?.controller && (await caches.has("transfigure"))) {
      // A visitor from 0.2: its service worker already serves this page
      // offline, so it needs this page's files until the new one takes over.
      const loaded = performance.getEntriesByType("resource").map((e) => e.name);
      const ours = loaded.filter((u) => u.startsWith(location.origin) && !u.endsWith("/sw.js"));
      sw.controller.postMessage({ keep: [new URL("/", location).href, ...new Set(ours)] });
    }
    const kept = await sw?.register("/sw.js");
    if (!kept || navigator.connection?.saveData) return;
    const idle = globalThis.requestIdleCallback ?? ((f) => setTimeout(f, 2000));
    const fill = () => idle(() => kept.active?.postMessage({ fill: true }));
    // After a deploy the service worker of the build before is still in
    // charge here, until the new one has all its files.
    sw.addEventListener("controllerchange", fill);
    await sw.ready;
    fill();
  } catch {
    // Private windows and odd hosts refuse service workers; nothing is lost.
  }
}

/** Say so when the app can't start, in place of "Loading…" for ever. */
function failed() {
  const line = document.querySelector("#boot [role=status]");
  if (line) line.textContent = "The converter didn’t load. Check your connection, then reload the page.";
}

globalThis.transfigure = { have, lanes, warm, run, cancel, dropped, keep_offline, quick_to_show };
import(manifest.app.js).then((app) => app.default({ module_or_path: manifest.app.wasm })).catch(failed);
