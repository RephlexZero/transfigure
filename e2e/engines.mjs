// The engines misbehaving, or being kept from the page. Usage: npm run e2e:engines -- [site]
import { browser, check, convert, listen, started, until } from "./lib.mjs";
import { serve } from "./serve.mjs";

const site = await serve(process.argv[2] ?? "dist");
const chrome = await browser();
const text = (name, body) => ({ name, mimeType: "text/plain", buffer: Buffer.from(body) });
const csv = text("plants.csv", "name,n\nFern,4\n");
const json = (out) => out?.bytes?.toString().includes('"Fern"');
const row = (page, name) => page.locator(".row", { hasText: name });

async function visit(before = () => {}) {
  const context = await chrome.newContext({ serviceWorkers: "block" });
  const page = await context.newPage();
  const said = listen(page);
  await before(page, context);
  await page.goto(site.url);
  await started(page);
  return { page, context, said };
}

try {
  {
    const { page, context, said } = await visit();
    const before = site.asked.length;
    const asked = () => site.asked.slice(before).filter((a) => a.path.endsWith(".wasm")).map((a) => a.path);
    check(asked().length === 0, "no engine is fetched before a file needs one");
    const [out] = await convert(page, [csv], "json");
    check(json(out) && asked().length === 1 && asked()[0].includes("/data-"), `a table fetches one engine: ${asked()}`);
    await convert(page, [text("more.csv", "name,n\nFern,5\n")], "json");
    check(asked().length === 1, "and fetches it once");
    check(said.length === 0, `no console errors ${said.join(" | ")}`);
    await context.close();
  }

  {
    const { page, context } = await visit((page) => page.addInitScript(() => delete globalThis.Worker));
    const [out] = await convert(page, [csv], "json");
    check(json(out), "converts where workers can't start");
    await context.close();
  }

  {
    const { page, context } = await visit((page) =>
      page.route("**/a/data-*.wasm", (route) => (page.found ? route.continue() : route.abort())));
    const [first] = await convert(page, [csv], "json");
    const why = await page.locator(".problem").textContent();
    check(first.failed && /couldn’t be downloaded/.test(why), `says that an engine didn't arrive: ${why}`);
    page.found = true;
    await page.getByRole("button", { name: "Try again" }).click();
    await row(page, "plants.csv").locator("button[title=Save]").waitFor({ timeout: 15000 });
    check(true, "and converts once it can be fetched");
    await context.close();
  }

  {
    // A worker whose engine breaks takes only its own file with it.
    const { page, context } = await visit((page) =>
      page.route("**/a/worker-*.js", async (route) => {
        const res = await route.fetch();
        const body = (await res.text()).replace(
          "const done = await perform(data, step);",
          'if (data.about[0].name === "bad.csv") throw new WebAssembly.RuntimeError("unreachable");\n$&',
        );
        await route.fulfill({ response: res, body });
      }));
    const [bad, good] = await convert(page, [text("bad.csv", "name\nFern\n"), csv], "json");
    check(bad.failed && json(good), `a crash costs one file: ${bad.failed}`);
    const [after] = await convert(page, [text("later.csv", "name\nFern\n")], "json");
    check(json(after), "and the next file gets a fresh worker");
    await context.close();
  }

  {
    const { page, context } = await visit();
    const rows = "name,n\n" + "Fern,4\n".repeat(900_000);
    await page.setInputFiles("input[type=file]", [text("huge.csv", rows)]);
    await row(page, "huge.csv").waitFor();
    await page.click(".btn-main");
    await page.locator(".is-busy").first().waitFor();
    await page.getByRole("button", { name: /stop|cancel/i }).first().click();
    await until(page, () => !document.querySelector(".is-busy"), null, 3000);
    check((await row(page, "huge.csv").locator("button[title=Save]").count()) === 0, "stopping stops at once and saves nothing");
    const [after] = await convert(page, [csv], "json");
    check(json(after), "and another file converts after it");
    await context.close();
  }

  {
    const context = await chrome.newContext();
    let page = await context.newPage();
    await page.goto(site.url);
    await started(page);
    const all = await page.evaluate(() =>
      Object.values(JSON.parse(document.querySelector("#manifest").textContent).engines).flatMap((e) => [e.js, e.wasm]));
    await until(page, async (all) => {
      const kept = new Set();
      for (const n of await caches.keys())
        for (const r of await (await caches.open(n)).keys()) kept.add(new URL(r.url).pathname);
      return all.every((f) => kept.has(f));
    }, all);
    check(true, "every engine is kept while the page is idle");
    await context.setOffline(true);
    await page.close();
    page = await context.newPage();
    await page.goto(site.url);
    await started(page);
    const [sheet] = await convert(page, [csv], "json");
    const [doc] = await convert(page, [text("notes.md", "# Fern\n\nGreen.\n")], "docx");
    check(json(sheet) && doc.bytes?.subarray(0, 2).toString() === "PK", "converts offline with engines never used before");
    await context.close();
  }
} finally {
  await chrome.close();
  site.close();
}
