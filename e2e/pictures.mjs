// Pictures the browser itself draws or reads. Usage: npm run e2e:pictures -- [site]
import { gzipSync } from "node:zlib";
import { browser, check, convert, listen, started } from "./lib.mjs";
import { serve } from "./serve.mjs";

const site = await serve(process.argv[2] ?? "dist");
const chrome = await browser();
const NS = 'xmlns="http://www.w3.org/2000/svg"';
const svg = (name, body) => ({ name, mimeType: "image/svg+xml", buffer: Buffer.from(body) });
const box = (style, more = "") => `<svg ${NS} viewBox="0 0 10 10">${more}<rect width="10" height="10" ${style}/></svg>`;

async function visit(before = () => {}) {
  const context = await chrome.newContext({ serviceWorkers: "block" });
  const page = await context.newPage();
  const said = listen(page);
  await before(page);
  await page.goto(site.url);
  await started(page);
  await page.evaluate(() => {
    globalThis.longest = 0;
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) globalThis.longest = Math.max(globalThis.longest, e.duration);
    }).observe({ type: "longtask" });
  });
  return { page, context, said };
}

/** The colour in the middle of a picture, read by a page of its own. */
const reader = await (await chrome.newContext()).newPage();
const middle = (bytes) =>
  reader.evaluate(async (all) => {
    const bitmap = await createImageBitmap(new Blob([new Uint8Array(all)]));
    const pen = new OffscreenCanvas(bitmap.width, bitmap.height).getContext("2d");
    pen.drawImage(bitmap, 0, 0);
    return [...pen.getImageData(bitmap.width >> 1, bitmap.height >> 1, 1, 1).data];
  }, [...bytes]);
/** What the page says about a result, in full. */
async function said_of(page) {
  await page.locator(".row-file").last().click();
  return page.locator(".problem, .notes").allTextContents().then((all) => all.join(" "));
}
const near = (a, b, by = 2) => a.every((v, i) => Math.abs(v - b[i]) <= by);

const poisoned = (page) =>
  page.addInitScript(() => {
    for (const kind of [CanvasRenderingContext2D, OffscreenCanvasRenderingContext2D]) {
      const read = kind.prototype.getImageData;
      kind.prototype.getImageData = function (...at) {
        const got = read.apply(this, at);
        for (let i = 0; i < got.data.length; i += 7) got.data[i] ^= 1;
        return got;
      };
    }
  });

try {
  {
    const { page, context, said } = await visit();
    const plain = box('fill="#2060c0"');
    const wide = Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(`<?xml version="1.0" encoding="UTF-16"?>${plain}`, "utf16le")]);
    const blue = [32, 96, 192, 255];
    for (const [file, want] of [
      [svg("plain.svg", plain), blue],
      [svg("wide.svg", wide), blue],
      [svg("zipped.svgz", gzipSync(plain)), blue],
      [svg("bare.svg", plain.replace(NS, "")), blue],
      [svg("variable.svg", box('class="a"', "<style>:root{--c:#2060c0}.a{fill:var(--c)}</style>")), blue],
      [svg("oklch.svg", box('style="fill:oklch(60% .2 150)"')), [0, 159, 58, 255]],
    ]) {
      const [out] = await convert(page, [file], "png");
      const got = out.bytes ? await middle(out.bytes) : out.failed;
      check(out.bytes && near(got, want, 6), `${file.name} is drawn in its colours: ${got}`);
    }
    check(said.length === 0, `no console errors ${said.join(" | ")}`);
    await context.close();
  }

  {
    const { page, context } = await visit();
    const outside = box('fill="#fff"').replace("</svg>", '<image href="https://example.com/logo.png" width="10" height="10"/></svg>');
    const [out] = await convert(page, [svg("outside.svg", outside)], "png");
    const row = await said_of(page);
    check(near(await middle(out.bytes), [255, 255, 255, 255]) && row.includes("logo.png"), `a picture kept elsewhere is left out and named: ${row}`);
    await context.close();
  }

  {
    const { page, context } = await visit();
    const clouds = `<filter id="f"><feTurbulence baseFrequency="0.05" numOctaves="1000000"/></filter>`;
    const swell = `<filter id="f">${'<feMorphology operator="dilate" radius="900"/>'.repeat(100)}</filter>`;
    const many = `<svg ${NS} viewBox="0 0 10 10">${'<path d="M0 0L9 9" stroke="red"/>'.repeat(150_000)}</svg>`;
    const from = Date.now();
    const took = [];
    const made = [];
    for (const file of [
      svg("clouds.svg", box('filter="url(#f)"', clouds)),
      svg("swell.svg", box('filter="url(#f)"', swell)),
      svg("many.svg", many),
    ]) {
      const at = Date.now();
      const [out] = await convert(page, [file], "png");
      made.push(out.bytes ?? (await said_of(page)));
      took.push(`${file.name} ${Date.now() - at} ms, longest ${Math.round(await page.evaluate(() => globalThis.longest))} ms`);
    }
    const [a, b, c] = made;
    const longest = await page.evaluate(() => globalThis.longest);
    check(a.length && /minutes to draw/.test(b) && /minutes to draw/.test(c), `heavy drawings are drawn or refused: ${b} ${c}`);
    check(longest < 1500 && Date.now() - from < 60_000, `and never freeze the page (${took.join("; ")})`);
    await context.close();
  }

  {
    const { page, context } = await visit(poisoned);
    const [out] = await convert(page, [svg("plain.svg", box('fill="#2060c0"'))], "png");
    const row = await said_of(page);
    check(near(await middle(out.bytes), [32, 96, 192, 255], 0) && row.includes("simpler way"), `a browser that changes pixels isn't used to draw: ${row}`);
    await context.close();
  }
} finally {
  await chrome.close();
  site.close();
}
