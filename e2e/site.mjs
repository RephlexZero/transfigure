// The pages themselves: without JavaScript, without a connection, and what
// they say about sizes and requests. Usage: npm run e2e:site -- [site] [--write]
// With --write the measured sizes are written down instead of checked.
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { brotliCompressSync, constants } from "node:zlib";
import { browser, check, convert, finished, listen, main, place, saved, started, until } from "./lib.mjs";
import { serve } from "./serve.mjs";

const args = process.argv.slice(2);
const write = args.includes("--write");
const [root = "dist", only] = args.filter((a) => a !== "--write");
const site = await serve(root);
const chrome = await browser();
const MEASURED = "crates/site/measured.json";
const pages = readdirSync(root).filter((f) => f.endsWith(".html")).map((f) => f.replace(".html", "").replace(/^index$/, ""));
const about = (p) => readFileSync(join(root, `${p || "index"}.html`), "utf8").match(/data-home="(\w+) (\w+)"/);
const landings = pages.filter((p) => p && about(p));
const samples = readdirSync("crates/site/samples").filter((f) => f !== "CREDITS.txt").map((f) => `crates/site/samples/${f}`);
const manifest = JSON.parse(readFileSync(join(root, "index.html"), "utf8").match(/id="manifest">(.*?)<\/script>/)[1]);
const DESK = { viewport: { width: 1440, height: 900 }, reducedMotion: "reduce" };
const PHONE = { viewport: { width: 390, height: 844 }, reducedMotion: "reduce" };

async function without_js() {
  for (const [size, options] of [["desktop", DESK], ["phone", PHONE]]) {
    const still = await chrome.newContext({ ...options, javaScriptEnabled: false });
    const live = await chrome.newContext({ ...options, serviceWorkers: "block" });
    const bad = [];
    for (const path of ["", ...landings]) {
      const [a, b] = [await still.newPage(), await live.newPage()];
      await a.goto(site.url + path);
      await b.goto(site.url + path);
      await started(b);
      await b.waitForTimeout(700);
      for (const what of ["#title", "#hero-plates .plate-in", "#hero-plates .plate-out"]) {
        const [p, q] = [await a.locator(what).boundingBox(), await b.locator(what).boundingBox()];
        if (!p || !q || ["x", "y", "width", "height"].some((k) => Math.abs(p[k] - q[k]) > 2)) bad.push(`/${path} ${what} ${JSON.stringify([p, q])}`);
      }
      for (const what of ["h1", "#faq h3", "footer a", path ? "main dl dt" : "#privacy h2"]) {
        if (!(await a.locator(what).first().isVisible())) bad.push(`/${path} has no ${what}`);
      }
      if (!(await a.locator("noscript p").first().isVisible())) bad.push(`/${path} doesn't say what is missing`);
      await a.close();
      await b.close();
    }
    const list = await still.newPage();
    await list.goto(`${site.url}formats`);
    for (const what of ["h1", "main h2", "main table thead th[scope=col]", "main tbody th[scope=row]", "main td a", "footer a"]) {
      if (!(await list.locator(what).first().isVisible())) bad.push(`/formats has no ${what}`);
    }
    const rows = await list.locator("main tbody th[scope=row]").count();
    if (rows < 40) bad.push(`/formats lists ${rows} formats`);
    await list.close();
    check(bad.length === 0, `${size}: ${landings.length + 1} pages read the same without JavaScript ${bad.slice(0, 6).join("\n     ")}`);
    await still.close();
    await live.close();
  }
  const narrow = await chrome.newContext({ viewport: { width: 320, height: 640 }, javaScriptEnabled: false });
  const small = await narrow.newPage();
  await small.goto(`${site.url}formats`);
  const wide = await small.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  check(wide <= 0, `/formats needs no sideways scrolling at 320 px: ${wide}`);
  await narrow.close();
}

async function links() {
  const context = await chrome.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  const bad = [];
  let seen = 0;
  for (const path of pages) {
    await page.goto(site.url + path);
    const hrefs = await page.locator("a[href]").evaluateAll((all) => all.map((a) => a.href));
    for (const href of new Set(hrefs)) {
      const url = new URL(href);
      if (!href.startsWith(site.url)) {
        if (url.protocol !== "https:") bad.push(`/${path}: ${href}`);
        continue;
      }
      seen++;
      const res = await fetch(href);
      const html = await res.text();
      if (res.status !== 200) bad.push(`/${path}: ${href} is ${res.status}`);
      else if (url.hash && !html.includes(`id="${url.hash.slice(1)}"`)) bad.push(`/${path}: nothing at ${href}`);
    }
  }
  await page.goto(`${site.url}formats`);
  const listed = await page.locator("main td a").evaluateAll((all) => all.map((a) => new URL(a.href).pathname.slice(1)));
  const missing = landings.filter((p) => !listed.includes(p));
  check(missing.length === 0, `/formats links to every conversion page ${missing.join(" ")}`);
  const foot = await page.locator("footer a[href='/formats']").count();
  check(foot === 1, "the footer links to /formats");
  check(bad.length === 0, `${seen} links lead somewhere ${bad.join(" | ")}`);
  check((await fetch(`${site.url}no-such-page`)).status === 404, "an address with nothing at it is a 404");
  await context.close();
}

/** Each page's own sample, converted as a visitor would. */
async function measured() {
  const now = {};
  const told = JSON.parse(readFileSync(MEASURED, "utf8"));
  const context = await chrome.newContext({ ...DESK, serviceWorkers: "block" });
  for (const path of landings) {
    const page = await context.newPage();
    const said = listen(page);
    await page.addInitScript(() => addEventListener("securitypolicyviolation", (e) => console.error(`refused ${e.blockedURI} ${e.violatedDirective}`)));
    await page.goto(site.url + path);
    await started(page);
    await page.getByRole("button", { name: "Try with a sample" }).click();
    await page.waitForSelector("#stage :is(.pick, .leaf)");
    const label = await main(page).textContent();
    await main(page).click();
    await finished(page);
    const out = await saved(page, () => main(page).click());
    const to = about(path)[2];
    const before = (await page.evaluate(() => performance.getEntriesByType("resource").filter((e) => /\/a\/sample-/.test(e.name)).map((e) => e.decodedBodySize))).reduce((a, b) => a + b, 0);
    const files = Number((await main(page).textContent()).match(/Save (\d+) files/)?.[1] ?? 1);
    now[path] = { before, after: out.bytes.length, ...(files > 1 ? { files } : {}) };
    const was = told[path] ?? (write ? now[path] : {});
    const close = write || Math.abs(out.bytes.length - was.after) <= was.after * 0.01;
    check(close && was.before === before && was.files === now[path].files && out.name.endsWith(files > 1 ? ".zip" : `.${to}`), `/${path}: ${label.trim()}, ${before} to ${out.bytes.length} bytes`);
    check(said.length === 0, `/${path}: nothing in the console ${said.join(" | ")}`);
    await page.close();
  }
  if (write) writeFileSync(MEASURED, `${JSON.stringify(now, null, 2)}\n`);
  await context.close();
}

async function counter() {
  for (const planted of [false, true]) {
    const context = await chrome.newContext(DESK);
    const page = await context.newPage();
    const asked = [];
    context.on("request", (r) => !r.serviceWorker() && /^http/.test(r.url()) && asked.push([new URL(r.url()).pathname, Date.now()]));
    if (planted) {
      await context.route("**/a/worker-*.js", async (route) => {
        const res = await route.fetch();
        await route.fulfill({ response: res, body: `${await res.text()}\nfetch("/robots.txt");` });
      });
    }
    await page.goto(site.url);
    await started(page);
    await page.waitForTimeout(1200);
    const from = Date.now();
    await page.setInputFiles("#picker", samples.slice(0, 17));
    await page.waitForSelector("[data-row]");
    await main(page).click();
    await finished(page);
    await page.waitForTimeout(900);
    // The list is written once someone comes near it.
    await page.locator("#log-n").scrollIntoViewIfNeeded();
    await page.waitForSelector("#log tr");
    await page.waitForTimeout(400);
    const { others, used, names } = await page.evaluate(() => ({
      others: Number(document.querySelector("#log-n").textContent),
      used: document.querySelector("#log-parts").textContent,
      names: [...document.querySelectorAll("#log tr")].map((r) => r.cells[0].textContent),
    }));
    const own = [manifest.worker, ...Object.values(manifest.engines).flatMap((e) => [e.js, e.wasm])];
    const extra = asked.filter(([p, at]) => at >= from && !own.includes(p)).map(([p]) => p);
    const paths = new Set(asked.map(([path]) => path.split("/").pop() || "index.html"));
    const missed = [...paths].filter((p) => !names.includes(p));
    const parts = Object.values(manifest.engines).flatMap((e) => [e.js, e.wasm]);
    const late = [...new Set(asked.filter(([p, at]) => at >= from && parts.includes(p)).map(([p]) => p.slice(3).split("-")[0]))];
    if (planted) {
      check(others >= 1, `a request made by a worker is counted: ${others}`);
    } else {
      check(others === 0, `converting 17 files makes no other requests: ${others} ${extra}`);
      check(missed.length === 0, `every request the browser made is on the list ${missed}`);
      check(late.length > 2 && late.every((n) => used.includes(n)), `and the parts it fetched are named: ${used}`);
    }
    await context.close();
  }
}

async function offline() {
  const context = await chrome.newContext(DESK);
  let page = await context.newPage();
  await page.goto(site.url);
  await started(page);
  const whole = Object.values(manifest.engines).flatMap((e) => [e.js, e.wasm]);
  await until(page, async (whole) => (await Promise.all(whole.map((u) => caches.match(u)))).every(Boolean), whole, 60000);
  await until(page, async (path) => Boolean(await caches.match(path)), "/formats", 60000);
  await context.setOffline(true);
  await page.close();
  page = await context.newPage();
  await page.goto(site.url);
  await started(page);
  await until(page, () => document.querySelector("#privacy").dataset.net === "offline");
  check(/everything it needs is already here/.test(await page.locator("#wire-live").textContent()), "offline, the page says that it has all it needs");
  const failed = [];
  for (const file of samples) {
    const [out] = await convert(page, [file]);
    if (!out.bytes?.length) failed.push(`${file}: ${out.failed}`);
  }
  check(failed.length === 0, `offline after one visit all ${samples.length} samples convert ${failed.join(" | ")}`);
  await page.goto(`${site.url}heic-to-jpg`);
  await started(page);
  const [photo] = await convert(page, ["crates/site/samples/Red boat.heic"]);
  check(photo.bytes?.[0] === 0xff, "and so does a photo on a page never opened before");
  await page.goto(`${site.url}formats`);
  check(/HEIC/i.test(await page.locator("main").textContent()), "and the page of formats opens too");
  await context.close();
}

/** The sheet leaves room for two lines; a third pushes the links onto a plate. */
/** The public build says nothing about videos, and can do no more with one
 *  than take the sound out of it. */
async function no_video() {
  const names = readdirSync(root, { recursive: true });
  const parts = names.filter((f) => /(^|\/)(media|films)-/.test(f));
  check(parts.length === 0 && !("media" in manifest.engines) && !("films" in manifest), `no engine, script or entry for videos ${parts}`);
  const bad = [];
  for (const name of names.filter((f) => /\.(html|js|css|txt|xml|wasm|webmanifest)$|_headers$/.test(f))) {
    const text = readFileSync(join(root, name), "latin1").replaceAll(/webmanifest|720px/g, "");
    for (const word of ["webm", "mediabunny", "VideoEncoder", "VideoDecoder", "without sound", "720p"]) {
      // The app names the kinds it refuses, and the engines that take the sound
      // out of a video know more kinds than they are given.
      if (/^a\/(?!app-).*wasm$/.test(name) || (word === "webm" && name.endsWith(".wasm"))) continue;
      if (text.toLowerCase().includes(word.toLowerCase())) bad.push(`${name}: ${word}`);
    }
  }
  check(bad.length === 0, `none of its files speaks of making one ${bad}`);
  check(!pages.some((p) => /-to-(mp4|mov|webm|mkv|gif)$/.test(p)), "no page offers one");

  for (const [size, options] of [["desktop", DESK], ["phone", PHONE]]) {
    const context = await chrome.newContext({ ...options, serviceWorkers: "block" });
    const page = await context.newPage();
    const said = listen(page);
    await page.goto(site.url);
    await started(page);
    for (const name of ["video.mp4", "video.mov"]) {
      const film = { name, mimeType: "", buffer: readFileSync(`crates/converter/tests/fixtures/audio/${name}`) };
      await place(page, [film]);
      await page.locator(".pick .word").click();
      const offered = await page.locator(".case-all .types button").allTextContents();
      const sound = ["mp3", "wav", "flac", "ogg", "aiff", "m4a", "base64"];
      const other = offered.map((t) => t.trim().replace(/^\./, "")).filter((t) => !sound.includes(t));
      check(offered.length > 1 && other.length === 0, `${size}: ${name} is offered ${offered.map((t) => t.trim()).join(" ")}`);
      await page.waitForFunction(() => document.activeElement.closest(".case-all"));
      await page.keyboard.press("Escape");
      check((await page.locator('[aria-label="Start time"], [aria-label="Picture size"], [aria-label="Picture quality"]').count()) === 0, "with nothing to trim or resize");
      const [made] = await convert(page, [film], "mp3");
      check(made.bytes?.length > 500, `its sound still becomes ${made.name ?? made.failed}, ${made.bytes?.length} bytes`);
    }
    await place(page, [{ name: "clip.webm", mimeType: "video/webm", buffer: Buffer.from("\x1a\x45\xdf\xa3\x42\x82\x84webm", "latin1") }]);
    const words = await page.locator("#notes").textContent();
    check(/can’t read/.test(words), `a .webm is refused by name: ${words}`);
    check(said.length === 0, `nothing in the console ${said.join(" | ")}`);
    await context.close();
  }
}

async function headings() {
  for (const width of [1024, 1440]) {
    const page = await (await chrome.newContext({ ...DESK, viewport: { width, height: 900 } })).newPage();
    const long = [];
    for (const slug of ["", ...landings]) {
      await page.goto(site.url + slug);
      await started(page);
      const lines = await page.locator("h1").evaluate((h) => h.getBoundingClientRect().height / parseFloat(getComputedStyle(h).lineHeight));
      if (Math.round(lines) > 2) long.push(slug);
    }
    check(long.length === 0, `every heading fits on two lines at ${width} ${long}`);
    await page.context().close();
  }
}

/** Bytes to fetch before the converter answers, as the host sends them: files
 *  packed quickly, and pages not at all. */
async function budgets() {
  const context = await chrome.newContext({ ...DESK, serviceWorkers: "block" });
  const page = await context.newPage();
  const seen = new Map();
  page.on("response", async (r) => {
    const path = new URL(r.url()).pathname;
    seen.set(path, readFileSync(join(root, path === "/" ? "index.html" : path)));
  });
  await page.addInitScript(() =>
    new MutationObserver(() => {
      if (document.body?.dataset.ready !== undefined) globalThis.answered ??= performance.now();
    }).observe(document, { attributes: true, childList: true, subtree: true }),
  );
  await page.goto(site.url);
  await started(page);
  await page.waitForFunction(() => globalThis.answered);
  await page.waitForLoadState("networkidle");
  const early = await page.evaluate(() =>
    performance.getEntriesByType("resource").filter((r) => r.startTime <= answered).map((r) => new URL(r.name).pathname),
  );
  for (const path of seen.keys()) if (path !== "/" && !early.includes(path)) seen.delete(path);
  const quick = { params: { [constants.BROTLI_PARAM_QUALITY]: 4 } };
  const packed = (path) => (/woff2|png|^\/$/.test(path) ? seen.get(path) : brotliCompressSync(seen.get(path), quick)).length;
  const sum = (test) => [...seen.keys()].filter((p) => test.test(p)).reduce((n, p) => n + packed(p), 0);
  const kinds = { page: /^\/$/, style: /css$/, app: /\/a\/app-/, fonts: /woff2$/, scripts: /\/a\/(?!app-).*js$/ };
  const sizes = Object.fromEntries(Object.entries(kinds).map(([k, t]) => [k, sum(t)]));
  const total = sum(/./);
  check(total <= 390_000, `${total} bytes before the converter answers: ${JSON.stringify(sizes)}`);
  const shift = await page.evaluate(
    () =>
      new Promise((ok) => {
        let n = 0;
        new PerformanceObserver((l) => l.getEntries().forEach((e) => (n += e.value))).observe({ type: "layout-shift", buffered: true });
        setTimeout(() => ok(n), 1500);
      }),
  );
  check(shift <= 0.01, `nothing moves while it loads: ${shift.toFixed(4)}`);
  const big = readdirSync(join(root, "a")).filter((f) => readFileSync(join(root, "a", f)).length > 20 * 2 ** 20);
  check(big.length === 0, `no file is over 20 MiB ${big}`);
  await context.close();
}

const all = { without_js, links, measured, counter, offline, headings, no_video, budgets };
try {
  for (const name of only?.split(",") ?? Object.keys(all)) {
    console.log(`\n# ${name}`);
    await all[name]();
  }
} finally {
  await chrome.close();
  site.close();
}
