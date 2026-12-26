// What the poster shows is true: the file, its result, and how alike they are.
// Usage: npm run e2e:poster -- [site]
import { readFileSync } from "node:fs";
import { browser, check, finished, link, listen, main, place, started } from "./lib.mjs";
import { serve } from "./serve.mjs";

const site = await serve(process.argv[2] ?? "dist");
const chrome = await browser();
const sample = (name) => `crates/site/samples/${name}`;
const fixture = (name) => `crates/converter/tests/fixtures/${name}`;

async function visit(before = () => {}) {
  const context = await chrome.newContext({ serviceWorkers: "block", reducedMotion: "reduce", viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const said = listen(page);
  await before(page);
  await page.goto(site.url);
  await started(page);
  return { page, context, said };
}

async function both_sides() {
  const { page, context, said } = await visit();
  for (const [path, to, kind] of [
    [fixture("image.heic"), "jpg", "pictures"],
    [fixture("image.tiff"), "png", "pictures"],
    [sample("Open day.pdf"), "docx", "words"],
    [sample("Allotment minutes.docx"), "pdf", "words"],
    [fixture("data.xlsx"), "csv", "words"],
    [fixture("audio-alac.m4a"), "wav", "sounds"],
  ]) {
    await place(page, [path], to);
    const before = "#stage .knock :is(.leaf, .wave), #stage .duo";
    await page.waitForSelector(before, { state: "attached", timeout: 20000 });
    const source = await page.locator("#stage .knock").first().textContent().catch(() => "");
    await main(page).click();
    await finished(page);
    await page.waitForSelector("#stage .print .result", { state: "attached" });
    await page.waitForTimeout(400);
    const seen = await page.evaluate(() => {
      const print = document.querySelector("#stage .print");
      const drawn = (e) => e?.naturalWidth > 0;
      return {
        pictures: drawn(print.querySelector("img.result")) && drawn(print.querySelector("img.orig")) && print.querySelector("img.result").src !== print.querySelector("img.orig").src,
        words: print.querySelector(".after .leaf")?.textContent.length > 10,
        sounds: new Set([...print.querySelectorAll("audio")].map((a) => a.src)).size === 2,
        bare: Boolean(print.querySelector(".bare")),
      };
    });
    const read = kind !== "words" || source.length > 10;
    check(seen[kind] && read && !seen.bare, `${path.split("/").pop()} and its .${to} are both shown, as ${kind}`);
    if (kind !== "sounds") continue;
    const plays = await page.evaluate(async () => {
      const load = (a) => new Promise((ok) => {
        a.onloadedmetadata = () => ok(a.duration);
        a.onerror = () => ok(0);
        a.preload = "metadata";
        a.load();
      });
      return Promise.all([...document.querySelectorAll("#stage audio")].map(load));
    });
    check(plays.every((s) => s > 0), `and both can be played, though the browser can't read this one: ${plays}`);
  }
  check(said.length === 0, `no console errors ${said.join(" | ")}`);
  await context.close();
}

async function harmless_svg() {
  const outside = [];
  const { page, context } = await visit(async (page) => {
    await page.addInitScript(() => {
      globalThis.drawings = [];
      const { createObjectURL } = URL;
      URL.createObjectURL = (blob) => {
        const url = createObjectURL.call(URL, blob);
        if (/svg/.test(blob.type)) drawings.push(url);
        return url;
      };
    });
    page.on("request", (r) => r.url().includes("example.com") && outside.push(r.url()));
    page.on("dialog", (d) => (outside.push("a dialog"), d.dismiss()));
  });
  const body = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 30" onload="alert(1)">
<script>fetch("https://example.com/script"); alert(2)</script>
<image href="https://example.com/picture.png" width="9" height="9"/><rect width="40" height="30" fill="#2060c0"/></svg>`;
  await place(page, [{ name: "bad.svg", mimeType: "image/svg+xml", buffer: Buffer.from(body) }], "png");
  await page.waitForSelector("#stage .duo", { state: "attached" });
  await main(page).click();
  await finished(page);
  await page.waitForTimeout(500);
  const unsafe = await page.evaluate(() => drawings);
  check(outside.length === 0, `a drawing with a script and a remote picture runs and asks for nothing: ${outside}`);
  check(unsafe.length === 0, `and has no address that would open as a page: ${unsafe}`);
  await context.close();
}

async function verdicts() {
  const { page, context } = await visit();
  const photo = readFileSync(sample("Pier.jpg")).toString("base64");
  const got = await page.evaluate(async (photo) => {
    const { press } = await import([...document.querySelectorAll("link[href*='/a/look-'], script[src*='/a/look-']")].map((e) => e.href || e.src)[0]);
    const from = await createImageBitmap(await (await fetch(`data:image/jpeg;base64,${photo}`).catch(() => new Response(Uint8Array.from(atob(photo), (c) => c.charCodeAt(0))))).blob());
    const canvas = new OffscreenCanvas(from.width, from.height);
    const pen = canvas.getContext("2d");
    pen.drawImage(from, 0, 0);
    const as = (type, quality) => canvas.convertToBlob({ type, quality });
    const png = await as("image/png");
    const [q85, q30] = [await as("image/jpeg", 0.85), await as("image/jpeg", 0.3)];
    pen.fillStyle = "#888";
    pen.fillRect(from.width * 0.7, from.height * 0.7, from.width * 0.3, from.height * 0.3);
    const ruined = await as("image/png");
    const score = (other) => press("like", png, { other });
    return { same: await score(png), q85: await score(q85), q30: await score(q30), ruined: await score(ruined) };
  }, photo);
  const words = Object.entries(got).map(([k, v]) => `${k} ${v.toFixed(3)}`).join(", ");
  check(got.same > 0.999 && got.q85 > 0.92, `an exact copy and one at quality 85 look the same: ${words}`);
  check(got.q30 <= 0.92 && got.ruined <= 0.92, "one at quality 30 and one with a ruined corner don't");
  await context.close();
}

async function tidy() {
  const { page, context } = await visit((page) =>
    page.addInitScript(() => {
      globalThis.urls = new Set();
      const { createObjectURL, revokeObjectURL } = URL;
      URL.createObjectURL = (b) => {
        const url = createObjectURL.call(URL, b);
        urls.add(url);
        return url;
      };
      URL.revokeObjectURL = (url) => (urls.delete(url), revokeObjectURL.call(URL, url));
    }));
  const pictures = await page.evaluate(() =>
    Array.from({ length: 50 }, (_, i) => {
      const canvas = Object.assign(document.createElement("canvas"), { width: 64, height: 48 });
      const pen = canvas.getContext("2d");
      pen.fillStyle = `hsl(${i * 7} 80% 50%)`;
      pen.fillRect(0, 0, 64, 48);
      return canvas.toDataURL("image/png").split(",")[1];
    }));
  const files = pictures.map((p, i) => ({ name: `p${i}.png`, mimeType: "image/png", buffer: Buffer.from(p, "base64") }));
  const count = () => page.evaluate(() => [urls.size, document.querySelectorAll("#start canvas").length]);
  const once = async (some) => {
    await place(page, some);
    await main(page).click();
    await finished(page);
    await page.waitForTimeout(400);
  };
  await once(files.slice(0, 1));
  await once(files.slice(0, 1));
  const before = await count();
  await place(page, files);
  const more = await page.locator(".frame.more").click({ trial: true, timeout: 3000 }).then(() => true, () => false);
  check(more, "the last of the small pictures can be pressed under the red plate");
  await once(files);
  await page.locator("#main-btn").evaluate(() => scrollTo(0, 1e6));
  await page.waitForTimeout(500);
  const during = await count();
  await once(files);
  await once(files.slice(0, 1));
  await once(files.slice(0, 1));
  const after = await count();
  check(after.join() === before.join(), `addresses and canvases go when their files do: ${before}, then ${during}, then ${after}`);
  await link(page, "Start again").click();
  await context.close();
}

async function no_press() {
  const { page, context } = await visit((page) => page.route("**/a/press-*.js", (route) => route.abort()));
  await place(page, [sample("Red boat.heic")]);
  await page.waitForSelector("#stage .duo");
  const drawn = await page.evaluate(() => {
    const img = document.querySelector("#stage .duo");
    return img.naturalWidth > 0 && getComputedStyle(img).visibility === "visible";
  });
  await main(page).click();
  await finished(page);
  check(drawn && (await page.locator('#main-btn[data-state="save"]').count()) === 1, "without the press the plain duotone shows and files convert");
  await context.close();
}

const all = { both_sides, harmless_svg, verdicts, tidy, no_press };
try {
  for (const name of process.argv[3]?.split(",") ?? Object.keys(all)) {
    console.log(`\n# ${name}`);
    await all[name]();
  }
} finally {
  await chrome.close();
  site.close();
}
