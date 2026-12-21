// Runs conversions in background workers, so the page stays responsive, a
// batch uses several cores, and a crash or a cancel only costs one worker.

const pool = [];
let broken = false;

/** How many conversions to run side by side. */
export function lanes() {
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
  const glue = [...document.querySelectorAll('link[rel="modulepreload"]')]
    .map((l) => l.href)
    .find((u) => !u.includes("/snippets/"));
  if (!glue) throw new Error("engine script not found");
  const worker = new Worker("/worker.js", { type: "module" });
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
export function run(module, job, transfer) {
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
export function cancel() {
  for (const slot of [...pool]) if (slot.job) drop(slot, "cancelled");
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

/** Keep the app on this device so it opens without a connection. */
export async function keep_offline() {
  if (!("serviceWorker" in navigator)) return;
  try {
    await navigator.serviceWorker.register("/sw.js");
    const { active } = await navigator.serviceWorker.ready;
    const loaded = performance
      .getEntriesByType("resource")
      .map((e) => e.name)
      .filter((u) => u.startsWith(location.origin) && !u.endsWith("/sw.js"));
    active?.postMessage({
      keep: [...new Set([new URL("/", location).href, new URL("/worker.js", location).href, ...loaded])],
    });
  } catch {
    // Private windows and odd hosts refuse service workers; nothing is lost.
  }
}
