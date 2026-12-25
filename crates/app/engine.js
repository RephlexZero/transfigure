// Runs conversions in background workers, so the page stays responsive, a
// batch uses several cores, and a crash or a cancel only costs one worker.
// One file is both the page's half and the workers' half: its name carries a
// hash of its contents, so neither can ever be paired with an older copy.

const pool = [];
let broken = false;

/** How many conversions to run side by side. */
function lanes() {
  if (broken) return 1;
  return Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 2) - 1));
}

function drop(slot, reason) {
  slot.worker.terminate();
  const i = pool.indexOf(slot);
  if (i >= 0) pool.splice(i, 1);
  slot.job?.reject(reason);
  slot.job = null;
}

function spawn(module) {
  // Trunk preloads the wasm-bindgen glue; the workers import the same file.
  const glue = document.querySelector('link[rel="modulepreload"]')?.href;
  if (!glue) throw new Error("engine script not found");
  const worker = new Worker(import.meta.url, { type: "module" });
  const slot = { worker, job: null, ready: false };
  worker.onerror = (e) => {
    e.preventDefault?.();
    if (!slot.ready) broken = true;
    drop(slot, slot.ready ? "crash" : "unavailable");
  };
  worker.onmessage = ({ data }) => {
    if (data.ready) {
      slot.ready = true;
    } else if (data.fatal) {
      broken = true;
      drop(slot, "unavailable");
    } else if (data.crash) {
      drop(slot, "crash");
    } else {
      const job = slot.job;
      slot.job = null;
      if (data.out) job?.resolve(data.out);
      else job?.reject(`error:${data.error}`);
    }
  };
  worker.postMessage({ glue, module });
  pool.push(slot);
  return slot;
}

/** Send one job to an idle worker. Rejects with "unavailable" when workers
 *  can't run here, "cancelled", "crash", or "error:<message>". */
function run(module, job, transfer) {
  return new Promise((resolve, reject) => {
    if (broken) return reject("unavailable");
    let slot = pool.find((s) => !s.job);
    try {
      slot ??= spawn(module);
    } catch {
      broken = true;
      return reject("unavailable");
    }
    slot.job = { resolve, reject };
    slot.worker.postMessage(job, transfer);
  });
}

/** Stop everything in progress. */
function cancel() {
  for (const slot of [...pool]) if (slot.job) drop(slot, "cancelled");
}

/** Every file in a drop, looking inside folders. Entries have to be taken
 *  before the first await: the DataTransfer is emptied after the event. */
async function dropped(transfer) {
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

const UNITS = { "": 1, px: 1, pt: 4 / 3, pc: 16, in: 96, cm: 96 / 2.54, mm: 96 / 25.4, em: 16 };
const SVG = "http://www.w3.org/2000/svg";
const MOST_PIXELS = 4096 * 4096; // the largest canvas every phone can hold
const MOST_SHAPES = 500_000;

function length(value) {
  const m = /^\s*([\d.]+(?:e[+-]?\d+)?)\s*([a-z]*)\s*$/i.exec(value ?? "");
  return m && m[2].toLowerCase() in UNITS ? parseFloat(m[1]) * UNITS[m[2].toLowerCase()] : NaN;
}

/** Shapes to draw once every <use> is followed. A small file can ask for
 *  billions, which would freeze the page. */
function shapes(root) {
  const known = new Map();
  const count = (el) => {
    if (known.has(el)) return known.get(el);
    known.set(el, 1); // a loop draws nothing more
    let n = 1;
    for (const child of el.children) n += count(child);
    if (el.localName === "use") {
      const href = el.getAttribute("href") ?? el.getAttributeNS("http://www.w3.org/1999/xlink", "href");
      const target = href?.startsWith("#") && root.ownerDocument.getElementById(href.slice(1));
      if (target) n += count(target);
    }
    known.set(el, n);
    return n;
  };
  return count(root);
}

/** Draw an SVG as the browser shows it, with its text, fonts and pictures.
 *  Resolves to nothing when this browser can't, and the engine draws it. */
async function draw_svg(bytes, longest) {
  try {
    let text = new TextDecoder().decode(bytes);
    if (!/<svg[^>]*\sxmlns\s*=/.test(text)) text = text.replace(/<svg/, `<svg xmlns="${SVG}"`);
    const root = new DOMParser().parseFromString(text, "image/svg+xml").documentElement;
    if (root.localName !== "svg" || root.querySelector("parsererror") || shapes(root) > MOST_SHAPES) return;

    const box = (root.getAttribute("viewBox") ?? "").trim().split(/[\s,]+/).map(Number);
    const boxed = box.length === 4 && box[2] > 0 && box[3] > 0;
    let w = length(root.getAttribute("width"));
    let h = length(root.getAttribute("height"));
    if (boxed && !(w > 0) && !(h > 0)) [, , w, h] = box;
    else if (boxed && !(w > 0)) w = (h * box[2]) / box[3];
    else if (boxed && !(h > 0)) h = (w * box[3]) / box[2];
    if (!(w > 0 && h > 0)) return;
    if (!boxed) root.setAttribute("viewBox", `0 0 ${w} ${h}`);

    // Small icons come out at a usable size; artwork keeps its own.
    const most = Math.max(w, h);
    const wanted = longest ? Math.min(longest, Math.max(most, 1024)) : Math.max(most, 1024);
    const scale = Math.min(wanted / most, Math.sqrt(MOST_PIXELS / (w * h)));
    const width = Math.max(1, Math.round(w * scale));
    const height = Math.max(1, Math.round(h * scale));
    root.setAttribute("width", width);
    root.setAttribute("height", height);
    root.style.setProperty("width", `${width}px`, "important");
    root.style.setProperty("height", `${height}px`, "important");

    const notes = [];
    if (scale < wanted / most) notes.push(`Drawn at ${width} × ${height}, the largest size a browser can draw.`);
    const linked = [...root.querySelectorAll("image, feImage")].filter((el) => {
      const href = el.getAttribute("href") ?? el.getAttributeNS("http://www.w3.org/1999/xlink", "href") ?? "";
      return href && !/^(data:|#)/.test(href);
    });
    if (linked.length) notes.push("Pictures this SVG links to, rather than holds, were left out.");

    const img = new Image();
    img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(new XMLSerializer().serializeToString(root))}`;
    await img.decode();
    const canvas = Object.assign(document.createElement("canvas"), { width, height });
    const pen = canvas.getContext("2d", { willReadFrequently: true });
    pen.drawImage(img, 0, 0, width, height);
    if (root.querySelector("image, style, foreignObject")) {
      // Safari can report an SVG as ready before the pictures inside it are.
      await new Promise((ok) => setTimeout(ok, 60));
      pen.clearRect(0, 0, width, height);
      pen.drawImage(img, 0, 0, width, height);
    }
    const { data } = pen.getImageData(0, 0, width, height);
    return { data: new Uint8Array(data.buffer), width, height, notes };
  } catch {
    // Unreadable, or drawn from something the canvas won't hand back.
  }
}

/** Keep the app on this device so it opens without a connection. */
async function keep_offline() {
  const sw = navigator.serviceWorker;
  try {
    if (sw?.controller && (await caches.has("transfigure"))) {
      // A visitor from 0.2: its service worker already serves this page
      // offline, so it needs this page's files until the new one takes over.
      const loaded = performance.getEntriesByType("resource").map((e) => e.name);
      const ours = loaded.filter((u) => u.startsWith(location.origin) && !u.endsWith("/sw.js"));
      sw.controller.postMessage({ keep: [new URL("/", location).href, ...new Set(ours)] });
    }
    await sw?.register("/sw.js");
  } catch {
    // Private windows and odd hosts refuse service workers; nothing is lost.
  }
}

/** Say so when the app can't start, in place of "Loading…" for ever. */
function watch_start() {
  const failed = () => {
    const line = document.querySelector("#boot [role=status]");
    if (line) line.textContent = "The converter didn’t load. Check your connection, then reload the page.";
  };
  const fatal = (e) => (e.target === window || e.target.tagName === "SCRIPT") && failed();
  addEventListener("error", fatal, true);
  addEventListener("unhandledrejection", failed);
}

function serve_page() {
  let engine;
  onmessage = async ({ data: m }) => {
    if (m.glue) {
      engine = import(m.glue).then(async (glue) => {
        await glue.default({ module_or_path: m.module });
        return glue;
      });
      engine.then(
        () => postMessage({ ready: true }),
        (e) => postMessage({ fatal: String(e) }),
      );
      return;
    }
    let glue;
    try {
      glue = await engine;
    } catch {
      return; // already reported as fatal
    }
    try {
      const out = m.names
        ? glue.worker_archive(m.names, m.files, m.format)
        : glue.worker_convert(m.bytes, m.config);
      postMessage({ out }, (out.files?.map((f) => f.data) ?? [out]).map((d) => d.buffer));
    } catch (e) {
      // The engine reports problems as strings. Anything else is a wasm trap,
      // which leaves the instance unusable.
      postMessage(typeof e === "string" ? { error: e } : { crash: true });
    }
  };
}

if (typeof document === "undefined") {
  serve_page();
} else {
  globalThis.transfigure = { lanes, run, cancel, dropped, draw_svg, keep_offline };
  watch_start();
}
