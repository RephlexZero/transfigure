// Runs the engines. A file goes through them one after another; when one
// makes several files, such as a page each, every file goes on to the next
// engine before another is made.
import { Port, canvas_is_honest, joined, raw } from "./port.js";

const engines = new Map();
const memories = [];

/** The browser's own decoder, for pictures we have none for. */
async function decode(blob) {
  if (!canvas_is_honest(new OffscreenCanvas(1, 1))) throw JSON.stringify({ fault: "Elsewhere", why: "DrawnByFallback" });
  let bitmap;
  try {
    bitmap = await createImageBitmap(blob, { premultiplyAlpha: "none" });
  } catch {
    throw JSON.stringify({ fault: "Damaged" });
  }
  const { width, height } = bitmap;
  const pen = new OffscreenCanvas(width, height).getContext("2d", { willReadFrequently: true });
  pen.drawImage(bitmap, 0, 0);
  bitmap.close();
  return raw(width, height, pen.getImageData(0, 0, width, height).data, true);
}

/** Set when an engine broke while another was waiting for it: the one that
 *  waited can only pass on text. */
let trap;

function run(inputs, about, hop, job, ended, step) {
  const pass = (...file) => {
    try {
      ended(...file);
    } catch (e) {
      if (typeof e !== "string") trap ??= e;
      throw e;
    }
  };
  const port = new Port(inputs, pass, step);
  try {
    const report = engines.get(hop.engine).run(port, JSON.stringify(about), JSON.stringify(hop), job);
    port.end();
    return JSON.parse(report);
  } catch (e) {
    throw trap ?? e;
  }
}

function follow(input, about, hops, job, step) {
  const [hop, ...rest] = hops;
  if (!hop) return { files: [{ ...about, parts: [input] }], reports: [] };
  const files = [];
  const later = [];
  const ended = (name, parts) => {
    const made = { name, id: hop.to };
    if (!rest.length) return files.push({ ...made, parts });
    const next = follow(joined(parts), made, rest, job, step);
    files.push(...next.files);
    later.push(...next.reports);
  };
  return { reports: [run([input], [about], hop, job, ended, step), ...later], files };
}

/** One job, from files to results. A fault is thrown as JSON text. */
export async function perform(m, step = () => {}) {
  for (const [name, { js, module }] of Object.entries(m.engines)) {
    if (engines.has(name)) continue;
    const glue = await import(js);
    memories.push((await glue.default({ module_or_path: module })).memory);
    engines.set(name, glue);
  }
  for (const [name, bytes] of Object.entries(m.packs ?? {})) {
    for (const engine of engines.values()) engine.provide(name, new Uint8Array(bytes));
  }

  let files = [];
  const reports = [];
  const { options, own, order } = m.job;
  for (const [i, file] of m.files.entries()) {
    let [input, about, hops] = [file, m.about[i], m.route.each[i]];
    if (hops[0]?.engine === "browser") {
      const blob = file instanceof Blob ? file : new Blob([file]);
      input = joined(await decode(blob));
      about = { ...about, id: hops[0].to };
      hops = hops.slice(1);
    }
    const job = JSON.stringify({ options, order, own: own[i] ? [own[i]] : [] });
    try {
      // An engine that has to wait for the browser goes first, by itself.
      const { film } = engines.get(hops[0]?.engine) ?? {};
      if (film) {
        const done = await film(file, about, hops[0], { options, own: own[i] }, step);
        reports.push(done.report);
        if (!done.file) continue;
        [input, about, hops] = [done.file, done.about, hops.slice(1)];
      }
      const done = follow(input, about, hops, job, step);
      files.push(...done.files);
      reports.push(...done.reports);
    } catch (e) {
      if (typeof e === "string") throw { fault: e, file: i };
      throw e;
    }
  }
  if (m.route.all) {
    const inputs = files.map((f) => (f.parts.length === 1 ? f.parts[0] : new Blob(f.parts)));
    const about = files.map(({ name, id }) => ({ name, id }));
    const all = typeof document === "undefined" ? inputs : files.map((f) => joined(f.parts));
    files = [];
    const ended = (name, parts) => files.push({ name, parts });
    reports.push(run(all, about, m.route.all, JSON.stringify(m.job), ended, step));
  }
  return { files: files.map(({ name, parts }) => ({ name, blob: parts[0] instanceof Blob && !parts[1] ? parts[0] : new Blob(parts) })), reports };
}

if (typeof document === "undefined") {
  postMessage({ up: true });
  // The page can't see what a worker asks for, so the worker says.
  new PerformanceObserver((list) => {
    postMessage({ fetched: list.getEntries().map((e) => [e.name, performance.timeOrigin + e.startTime, e.decodedBodySize]) });
  }).observe({ type: "resource", buffered: true });
  onmessage = async ({ data }) => {
    let last = 0;
    const step = (done, total) => {
      const now = performance.now();
      if (now - last < 50) return;
      last = now;
      postMessage({ step: [done, total] });
    };
    try {
      const done = await perform(data, step);
      postMessage({ done, memory: memories.reduce((n, m) => n + m.buffer.byteLength, 0) });
    } catch (e) {
      // Engines give their reasons as text. Anything else is a WASM trap,
      // which leaves the engine unusable.
      if (typeof e === "string") postMessage({ fault: e, file: 0 });
      else if (e?.fault) postMessage(e);
      else postMessage({ crash: true });
    }
  };
}
