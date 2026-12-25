// Pictures that only a page can draw.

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
 *  Resolves to nothing when this browser can't, and our own engine does it. */
export async function draw_svg(bytes, longest) {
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
    const about = (code, count, what) => notes.push({ code, count, what });
    if (scale < wanted / most) about("Shrunk", 1, [`${width} × ${height} pixels`]);
    const linked = [...root.querySelectorAll("image, feImage")].filter((el) => {
      const href = el.getAttribute("href") ?? el.getAttributeNS("http://www.w3.org/1999/xlink", "href") ?? "";
      return href && !/^(data:|#)/.test(href);
    });
    if (linked.length) {
      const names = linked.map((el) => (el.getAttribute("href") ?? el.getAttributeNS("http://www.w3.org/1999/xlink", "href")).split("/").pop());
      about("OutsideFilesMissing", linked.length, names.slice(0, 3).map((n) => n.slice(0, 80)));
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
