// What axe can tell about every state, in both themes and at both sizes.
// Usage: npm run e2e:a11y -- [site]
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { browser, check, finished, main, place, started } from "./lib.mjs";
import { pdf } from "./pdf.mjs";
import { serve } from "./serve.mjs";

const axe = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");
const site = await serve(process.argv[2] ?? "dist");
const chrome = await browser();
const sample = (name) => `crates/site/samples/${name}`;
const pier = readFileSync(sample("Pier.jpg"));
const cut = { name: "cut.jpg", mimeType: "image/jpeg", buffer: pier.subarray(0, pier.length * 0.6) };
const many = ["IMG_2041.heic", "IMG_2042.heic", "IMG_2043.heic", "Seed order.csv", "Pier.jpg", "Choir rehearsal.m4a"].map(sample);

const hold = (page) =>
  page.evaluate(() => {
    const run = transfigure.run;
    transfigure.run = (task, hear) => (task.aside ? run(task, hear) : new Promise(() => {}));
  });
const one = (page) => place(page, [sample("Red boat.heic")]);
const convert = async (page) => {
  await main(page).click();
  await finished(page);
};

const STATES = {
  start: async () => {},
  "one file": one,
  "every format": async (page) => {
    await one(page);
    await page.locator(".pick .word").click();
  },
  converting: async (page) => {
    await hold(page);
    await one(page);
    await main(page).click();
  },
  result: async (page) => {
    await one(page);
    await convert(page);
  },
  adjusting: async (page) => {
    await one(page);
    await convert(page);
    await page.getByRole("button", { name: "Adjust the size" }).click();
  },
  error: async (page) => {
    await place(page, [cut]);
    await main(page).click();
    await page.waitForSelector(".fault");
  },
  "a locked file": async (page) => {
    await place(page, ["e2e/files/userpw.pdf"], "pdf");
    await main(page).click();
    await page.waitForSelector(".fault input[type=password]");
  },
  "pages in order": async (page) => {
    await place(page, [pdf("a", 3), pdf("b", 2)], "pdf");
    await page.locator(".page").nth(2).click();
    await page.getByRole("button", { name: "Turn" }).click();
    await page.waitForSelector(".page img");
  },
  files: (page) => place(page, many),
  "files done": async (page) => {
    await place(page, many);
    await convert(page);
  },
};

async function look(name, options, act, path = "", before = () => {}) {
  const context = await chrome.newContext({ serviceWorkers: "block", reducedMotion: "reduce", ...options });
  const page = await context.newPage();
  await before(page);
  await page.goto(site.url + path);
  if (act) {
    await started(page);
    await act(page);
  }
  await page.waitForTimeout(500);
  await page.evaluate(axe);
  const found = await page.evaluate(async () => {
    const { violations } = await axe.run(document, { resultTypes: ["violations"] });
    return violations.map((v) => `${v.id}: ${v.nodes.slice(0, 4).map((n) => `${n.target} ${n.any[0]?.message ?? ""}`).join("; ")}`);
  });
  check(found.length === 0, `${name} ${found.join("\n     ")}`);
  await context.close();
}

try {
  for (const [state, act] of Object.entries(STATES)) {
    for (const colorScheme of ["light", "dark"]) {
      await look(`${state}, desktop, ${colorScheme}`, { viewport: { width: 1440, height: 900 }, colorScheme }, act);
      await look(`${state}, phone, ${colorScheme}`, { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, colorScheme }, act);
    }
  }
  for (const colorScheme of ["light", "dark"]) {
    const desk = { viewport: { width: 1440, height: 900 }, colorScheme };
    await look(`a conversion page, ${colorScheme}`, desk, async () => {}, "heic-to-jpg");
    await look(`licences, ${colorScheme}`, desk, null, "licences");
    await look(`nothing there, ${colorScheme}`, desk, null, "nothing-here");
    await look(`loading, ${colorScheme}`, desk, null, "", (page) => page.route("**/a/app-*.wasm", () => {}));
    await look(`failed loading, ${colorScheme}`, desk, null, "", (page) => page.route("**/a/app-*.wasm", (route) => route.abort()));
    await look(`forced colours, ${colorScheme}`, { ...desk, forcedColors: "active" }, STATES["files done"]);
    await look(`forced colours with pages, ${colorScheme}`, { ...desk, forcedColors: "active" }, STATES["pages in order"]);
  }
} finally {
  await chrome.close();
  site.close();
}
