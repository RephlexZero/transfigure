// A returning visitor after a deploy. Usage: npm run e2e:upgrade -- <old site> [new site]
// Both are folders laid out as served; keep a copy of the live site as the old one.
import { cpSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { browser, check, convert, listen, started, until } from "./lib.mjs";
import { serve } from "./serve.mjs";

const [older, newer = "dist"] = process.argv.slice(2);
const csv = { name: "plants.csv", mimeType: "text/csv", buffer: Buffer.from("name,n\nFern,4\n") };
const scratch = mkdtempSync(join(tmpdir(), "tf-upgrade-"));
const chrome = await browser();

const cached = (page) =>
  page.evaluate(async () => {
    const out = {};
    for (const n of await caches.keys()) out[n] = (await (await caches.open(n)).keys()).map((r) => new URL(r.url).pathname);
    return out;
  });
const settled = (page, dir) =>
  until(
    page,
    async ([build, count]) => {
      const r = await navigator.serviceWorker.getRegistration();
      return r && !r.installing && !r.waiting && r.active?.state === "activated" &&
        (await (await caches.open(build)).keys()).length === count;
    },
    [buildOf(dir), filesOf(dir).length + moreOf(dir).length],
  );
const listOf = (dir, list) => JSON.parse(readFileSync(join(dir, "sw.js"), "utf8").match(new RegExp(`${list} = (\\[.*\\]);`))[1]);
const filesOf = (dir) => listOf(dir, "FILES");
const moreOf = (dir) => listOf(dir, "MORE");
const buildOf = (dir) => `tf-${readFileSync(join(dir, "sw.js"), "utf8").match(/BUILD = "(\w+)"/)[1]}`;
const running = (page) => page.evaluate(() => JSON.parse(document.querySelector("#manifest").textContent).app.js);
const glueOf = (dir) => `/a/${readdirSync(join(dir, "a")).find((f) => /^app-.*\.js$/.test(f))}`;

async function works(page, what) {
  const [out] = await convert(page, [csv], "json");
  check(out.bytes?.toString().includes('"Fern"'), `${what}: converts`);
}

async function upgrade(label, from, to, { stale = true } = {}) {
  console.log(`\n# ${label}`);
  const site = await serve(from);
  const context = await chrome.newContext();
  let page = await context.newPage();
  await page.goto(site.url);
  await started(page);
  if (stale) {
    await until(page, async () => (await navigator.serviceWorker.getRegistration())?.active?.state === "activated" && (await caches.keys()).length > 0);
    await page.waitForTimeout(1500);
    await page.reload();
    await started(page);
  }
  const open = page;
  site.root = to;

  // A tab left open across the deploy still converts.
  await works(open, "tab open since before");

  page = await context.newPage();
  const said = listen(page);
  await page.goto(site.url);
  await started(page);
  check((await running(page)) === glueOf(to), "first visit after the deploy runs the new build");
  await works(page, "first visit");
  await settled(page, to);
  for (const n of [1, 2]) {
    await page.reload();
    await started(page);
    check((await running(page)) === glueOf(to), `reload ${n} runs the new build`);
  }
  await works(page, "after two reloads");
  const kept = await cached(page);
  check(!Object.values(kept).flat().some((p) => p.startsWith("/snippets/")), "no unhashed script is kept");
  check(kept[buildOf(to)]?.length === filesOf(to).length + moreOf(to).length, "the new build is kept whole");

  await context.setOffline(true);
  site.close();
  await page.close();
  await open.close();
  page = await context.newPage();
  const silent = listen(page);
  await page.goto(site.url);
  await started(page);
  check((await running(page)) === glueOf(to), "offline runs the new build");
  await works(page, "offline");
  check(said.length === 0 && silent.length === 0, `no console errors ${[...said, ...silent].join(" | ")}`);
  await context.close();
}

try {
  if (older) await upgrade(`${older} to ${newer}`, older, newer);

  // The next deploy after this one, with every script changed.
  const next = join(scratch, "next");
  cpSync(newer, next, { recursive: true });
  const renamed = new Map(
    readdirSync(join(next, "a"))
      .filter((f) => f.endsWith(".js"))
      .map((f) => [f, f.replace(/-\w+/, "-0123456789abcdef")]),
  );
  const rename = (text) => [...renamed].reduce((t, [from, to]) => t.replaceAll(from, to), text);
  for (const [from, to] of renamed) {
    writeFileSync(join(next, "a", to), `${rename(readFileSync(join(next, "a", from), "utf8"))}\n// changed\n`);
    rmSync(join(next, "a", from));
  }
  for (const page of readdirSync(next).filter((f) => f.endsWith(".html"))) {
    const html = rename(readFileSync(join(next, page), "utf8"))
      .replace(/ integrity="[^"]+"/g, "")
      .replace(/"build":"\w+"/, '"build":"0000000000000002"');
    writeFileSync(join(next, page), html);
  }
  const sw = rename(readFileSync(join(next, "sw.js"), "utf8")).replace(/BUILD = "\w+"/, 'BUILD = "0000000000000002"');
  writeFileSync(join(next, "sw.js"), sw);
  await upgrade("this build to one with every script changed", newer, next);

  console.log("\n# an update that breaks off partway");
  for (const lost of filesOf(next).filter((f) => f !== "/")) {
    const site = await serve(newer);
    const context = await chrome.newContext();
    let page = await context.newPage();
    await page.goto(site.url);
    await started(page);
    await settled(page, newer);
    // The new worker arrives but one of its files does not.
    site.root = next;
    site.broken.add(lost);
    await page.evaluate(async () => (await navigator.serviceWorker.getRegistration()).update().catch(() => {}));
    await page.waitForTimeout(700);
    await context.setOffline(true);
    site.close();
    await page.close();
    page = await context.newPage();
    await page.goto(site.url);
    const ok = await started(page).then(() => running(page), () => null);
    check(ok === glueOf(newer), `without ${lost} the old build still opens offline`);
    await context.close();
  }

  console.log("\n# a page answered in place of a script");
  const mixed = join(scratch, "mixed");
  cpSync(newer, mixed, { recursive: true });
  rmSync(join(mixed, "404.html"));
  const wasm = readdirSync(join(mixed, "a")).find((f) => /^app-.*\.wasm$/.test(f));
  rmSync(join(mixed, "a", wasm));
  const site = await serve(mixed);
  const context = await chrome.newContext();
  const page = await context.newPage();
  await page.goto(site.url);
  await page.waitForFunction(() => /didn’t load/.test(document.querySelector("#facts").textContent), null, { timeout: 15000 }).then(
    () => check(true, "a failed start says so"),
    () => check(false, "a failed start says so"),
  );
  site.root = newer;
  await page.reload();
  await started(page);
  check(true, "and the page recovers once the file is there");
  const lost = await fetch(`${site.url}not-here.wasm`);
  check(lost.status === 404, "a missing file is a 404");
  await context.close();
  site.close();
} finally {
  await chrome.close();
  rmSync(scratch, { recursive: true, force: true });
}
