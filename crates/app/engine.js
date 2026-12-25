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
      postMessage({ out }, [out.buffer]);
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
  globalThis.transfigure = { lanes, run, cancel, dropped, keep_offline };
  watch_start();
}
