// What the poster shows of a file, for everything a page can read itself.
import { draw_svg } from "./pixels.js";

const manifest = JSON.parse(document.getElementById("manifest").textContent);
const MOST_BARS = 96;

let worker = null;
let last = 0;
const orders = new Map();

export function hire() {
  if (worker) return worker;
  worker = new Worker(manifest.press, { type: "module" });
  worker.onmessage = ({ data: m }) => {
    if (m.fetched) return void dispatchEvent(new CustomEvent("fetched", { detail: m.fetched }));
    const order = orders.get(m.id);
    orders.delete(m.id);
    if ("error" in m) order?.no(m.error);
    else order?.ok(m.out);
  };
  worker.onerror = () => {
    orders.forEach((order) => order.no("press"));
    orders.clear();
    worker = null;
  };
  return worker;
}

/** Have `press.js` do something with a picture. Where it can't be had, the
 *  picture is still shown, just not made smaller first. */
export async function press(job, blob, more = {}) {
  try {
    return await new Promise((ok, no) => {
      const id = ++last;
      orders.set(id, { ok, no });
      hire().postMessage({ id, job, blob, ...more });
    });
  } catch (e) {
    if (e !== "press" || job !== "copy") throw e;
    const { width: w, height: h } = await createImageBitmap(blob);
    return { w, h };
  }
}

/** A colour from the stylesheet. */
export const ink = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

/** Print a picture's two halftones, one on each plate. Until they come, or
 *  where they can't, the plates show something plainer. */
export async function halftone(blue, red, blob) {
  const w = Math.min(1500, Math.round(blue.clientWidth * Math.min(2, devicePixelRatio)));
  const h = Math.round((w * blue.clientHeight) / blue.clientWidth);
  const lite = !matchMedia("(prefers-color-scheme: dark)").matches;
  const made = await press("plates", blob, { w, h, lite, inks: [ink("--blue"), ink("--red")] });
  [blue, red].forEach((plate, i) => {
    const canvas = Object.assign(document.createElement("canvas"), { width: w, height: h });
    canvas.getContext("bitmaprenderer").transferFromImageBitmap(made[i]);
    plate.querySelectorAll("canvas, .knock").forEach((old) => old.remove());
    plate.prepend(canvas);
  });
}

/** An SVG as a picture of itself, so that nothing inside it runs or loads. */
export async function drawing(blob, edge) {
  const drawn = await draw_svg(new Uint8Array(await blob.arrayBuffer()), edge);
  if (!drawn) throw "not drawn";
  const canvas = Object.assign(document.createElement("canvas"), { width: drawn.width, height: drawn.height });
  canvas.getContext("2d").putImageData(new ImageData(drawn.data, drawn.width, drawn.height), 0, 0);
  return new Promise((ok, no) => canvas.toBlob((b) => (b ? ok(b) : no("not drawn")), "image/png"));
}

/** How loud a sound is along its length, from 0 to 1. */
export async function wave(blob) {
  const sound = await new OfflineAudioContext(1, 1, 22050).decodeAudioData(await blob.arrayBuffer());
  const bars = new Float64Array(MOST_BARS);
  const step = sound.length / MOST_BARS;
  for (let c = 0; c < sound.numberOfChannels; c++) {
    const data = sound.getChannelData(c);
    for (let i = 0; i < MOST_BARS; i++) {
      const to = Math.min(data.length, (i + 1) * step);
      for (let j = Math.floor(i * step); j < to; j += 8) bars[i] = Math.max(bars[i], Math.abs(data[j]));
    }
  }
  const top = Math.max(...bars) || 1;
  return [sound.duration, [...bars].map((v) => v / top)];
}

/** The start of a text file, whichever way its letters are stored. */
export async function words(blob, most) {
  const bytes = new Uint8Array(await blob.slice(0, most).arrayBuffer());
  const [a, b] = bytes;
  if (a === 0xff && b === 0xfe) return new TextDecoder("utf-16le").decode(bytes);
  if (a === 0xfe && b === 0xff) return new TextDecoder("utf-16be").decode(bytes);
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes, { stream: true });
  } catch {
    return new TextDecoder("windows-1252").decode(bytes);
  }
}

/** The first page or so of an HTML document, as [kind, text] pairs. The
 *  parsed document is inert: nothing in it runs or loads. */
export async function leaf(blob) {
  const page = new DOMParser().parseFromString(await words(blob, 400_000), "text/html");
  page.querySelectorAll("script, style, title, template").forEach((el) => el.remove());
  const out = [];
  let length = 0;
  for (const el of page.body.querySelectorAll("h1, h2, h3, h4, h5, h6, p, li, tr, pre, blockquote, dt, dd")) {
    if (el.localName !== "tr" && el.closest("tr")) continue;
    if (el.localName !== "li" && el.closest("li, blockquote") !== el && el.closest("li, blockquote")) continue;
    const text = (el.localName === "tr" ? [...el.cells].map((c) => c.textContent.trim()).join("   ") : el.textContent)
      .replace(/\s+/g, " ")
      .trim();
    if (!text) continue;
    const kind = el.localName === "h1" ? "h4" : /^h/.test(el.localName) ? "h5" : "p";
    out.push([kind, (el.localName === "li" ? "• " : "") + text.slice(0, 900)]);
    if ((length += text.length) > 1800 || out.length > 40) break;
  }
  return out;
}

/** The first rows of a table written as text. */
export async function rows(blob, most_rows = 9, most_columns = 5) {
  const text = await words(blob, 64_000);
  const line = text.slice(0, text.search(/\r?\n|$/));
  const mark = ["\t", ";", ","].map((m) => [line.split(m).length, m]).sort((a, b) => b[0] - a[0])[0][1];
  const out = [[""]];
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    const row = out.at(-1);
    if (quoted) {
      if (c !== '"') row[row.length - 1] += c;
      else if (text[i + 1] === '"') row[row.length - 1] += text[++i];
      else quoted = false;
    } else if (c === '"' && !row.at(-1)) quoted = true;
    else if (c === mark) row.push("");
    else if (c === "\n") {
      if (out.length === most_rows) break;
      out.push([""]);
    } else if (c !== "\r") row[row.length - 1] += c;
  }
  if (out.at(-1).join("") === "") out.pop();
  return out.map((row) => row.slice(0, most_columns).map((cell) => cell.slice(0, 60)));
}

const watcher =
  globalThis.IntersectionObserver &&
  new IntersectionObserver(
    (entries) => {
      for (const { isIntersecting, target } of entries) {
        if (!isIntersecting) continue;
        watcher.unobserve(target);
        target.seen?.();
      }
    },
    { rootMargin: "400px" },
  );

/** Calls back once, when something is about to scroll into view. */
export function seen(el, then) {
  if (!watcher) return then();
  el.seen = then;
  watcher.observe(el);
}
