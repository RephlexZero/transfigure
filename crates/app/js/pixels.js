// Pictures that only a page can draw.
import { canvas_is_honest } from "./port.js";

const UNITS = { "": 1, px: 1, pt: 4 / 3, pc: 16, in: 96, cm: 96 / 2.54, mm: 96 / 25.4, em: 16 };
const SVG = "http://www.w3.org/2000/svg";
const MOST_PIXELS = 4096 * 4096; // the largest canvas every phone can hold
const MOST_SHAPES = 100_000;
const MOST_EFFORT = 2e9; // pixel reads by effects; about a second on a phone
const MOST_TEXT = 100_000_000;
const XLINK = "http://www.w3.org/1999/xlink";
const link = (el) => el.getAttribute("href") ?? el.getAttributeNS(XLINK, "href") ?? "";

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
      const href = link(el);
      const target = href.startsWith("#") && root.ownerDocument.getElementById(href.slice(1));
      if (target) n += count(target);
    }
    known.set(el, n);
    return n;
  };
  return count(root);
}

/** The text of an SVG, which may be gzipped or in UTF-16. */
async function words(bytes) {
  if (bytes[0] === 0x1f && bytes[1] === 0x8b) {
    const parts = [];
    let size = 0;
    const plain = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip")).getReader();
    for (let part; !(part = await plain.read()).done; parts.push(part.value)) {
      if ((size += part.value.length) > MOST_TEXT) throw new Error("too long");
    }
    bytes = new Uint8Array(await new Blob(parts).arrayBuffer());
  }
  const [a, b] = bytes;
  const wide = a === 0xff && b === 0xfe ? "utf-16le" : a === 0xfe && b === 0xff ? "utf-16be" : "utf-8";
  return new TextDecoder(wide).decode(bytes);
}

/** Pixel reads that all effects together need, roughly. */
function effort(root, pixels, scale) {
  const numbers = (el, name) => (el.getAttribute(name) ?? "").trim().split(/[\s,]+/).map((n) => parseFloat(n) || 0);
  const step = (el) => {
    switch (el.localName) {
      case "feMorphology": {
        const [x, y = x] = numbers(el, "radius");
        return 2 * (x + y) * scale + 2;
      }
      case "feConvolveMatrix": {
        const [x, y = x] = numbers(el, "order");
        return (x || 3) * (y || 3);
      }
      case "feTurbulence":
        return 20 * (numbers(el, "numOctaves")[0] || 1);
      default:
        return 8;
    }
  };
  let all = 0;
  for (const filter of root.querySelectorAll("filter")) {
    const uses = [...root.querySelectorAll("[filter], [style*=filter]")].filter((el) =>
      `${el.getAttribute("filter")} ${el.getAttribute("style")}`.includes(`#${filter.id}`)).length;
    all += Math.max(uses, 1) * [...filter.children].reduce((n, el) => n + step(el), 0) * pixels;
  }
  return all;
}

/** An SVG with its size settled, or nothing when it would hold the page up. */
async function readied(bytes, longest) {
  let text = await words(bytes);
  if (!/<svg[^>]*\sxmlns\s*=/.test(text)) text = text.replace(/<svg/, `<svg xmlns="${SVG}"`);
  if (/\sxlink:/.test(text) && !/xmlns:xlink/.test(text)) text = text.replace(/<svg/, `<svg xmlns:xlink="${XLINK}"`);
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
  const cost = () => effort(root, width * height, scale);
  return { root, width, height, cost, shrunk: scale < wanted / most };
}

/** Whether the page can show this SVG without freezing. */
export async function quick_to_show(file) {
  try {
    const drawing = await readied(new Uint8Array(await file.arrayBuffer()), 1024);
    return !!drawing && drawing.cost() <= MOST_EFFORT;
  } catch {
    return false;
  }
}

/** Draw an SVG as the browser shows it, with its text, fonts and pictures.
 *  Resolves to nothing when this browser can't, and our own engine does it. */
export async function draw_svg(bytes, longest) {
  try {
    if (!canvas_is_honest(document.createElement("canvas"))) return;
    const drawing = await readied(bytes, longest);
    if (!drawing) return;
    const { root, width, height, cost, shrunk } = drawing;
    // Each octave is half as strong as the last; nobody sees more than ten.
    for (const el of root.querySelectorAll("feTurbulence")) {
      if (parseFloat(el.getAttribute("numOctaves")) > 10) el.setAttribute("numOctaves", 10);
    }
    if (cost() > MOST_EFFORT) return;
    root.setAttribute("width", width);
    root.setAttribute("height", height);
    root.style.setProperty("width", `${width}px`, "important");
    root.style.setProperty("height", `${height}px`, "important");

    const notes = [];
    const about = (code, count, what) => notes.push({ code, count, what });
    if (shrunk) about("Shrunk", 1, [`${width} × ${height} pixels`]);
    // Pictures in other files are never fetched, and would show as broken.
    const linked = [...root.querySelectorAll("image, feImage")].filter((el) => link(el) && !/^(data:|#)/i.test(link(el).trim()));
    if (linked.length) {
      const names = linked.map((el) => link(el).split("/").pop());
      about("OutsideFilesMissing", linked.length, names.slice(0, 3).map((n) => n.slice(0, 80)));
      linked.forEach((el) => el.remove());
    }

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
    return { data, width, height, notes };
  } catch {
    // Unreadable, or drawn from something the canvas won't hand back.
  }
}
