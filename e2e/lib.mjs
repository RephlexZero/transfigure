import { chromium } from "playwright-core";

export const browser = () =>
  chromium.launch({
    executablePath: process.env.CHROME,
    channel: process.env.CHROME ? undefined : "chrome",
  });

/** Collect whatever the page complains about. */
export function listen(page) {
  const said = [];
  // Playwright doesn't wait for the browser to hand it the file dialog, so
  // asking only just before a key is pressed can be too late.
  page.on("filechooser", () => {});
  page.on("console", (m) => m.type() === "error" && said.push(m.text()));
  page.on("pageerror", (e) => said.push(String(e)));
  return said;
}

/** The converter answers, in this interface or the one before it. */
export const started = (page) =>
  page.waitForFunction(
    () => document.body.dataset.ready !== undefined || (!document.querySelector("#boot") && document.querySelector("#converter")),
    null,
    { timeout: 30000 },
  );

/** Poll an async question; `waitForFunction` takes a pending promise as a yes. */
export async function until(page, ask, arg, ms = 30000) {
  for (const end = Date.now() + ms; Date.now() < end; await page.waitForTimeout(100)) {
    if (await page.evaluate(ask, arg)) return;
  }
  throw new Error(`still not true after ${ms} ms: ${ask}`);
}

/** What clicking something saves. */
export async function saved(page, click) {
  const [download] = await Promise.all([page.waitForEvent("download"), click()]);
  const chunks = [];
  for await (const c of await download.createReadStream()) chunks.push(c);
  return { name: download.suggestedFilename(), bytes: Buffer.concat(chunks) };
}

export const main = (page) => page.locator("#main-btn");
export const link = (page, name) => page.locator("#links").getByRole("button", { name });

/** Every conversion is over, whichever way it went. */
export const finished = (page) =>
  page.waitForFunction(
    () =>
      document.querySelector("#stage").dataset.busy === undefined &&
      document.querySelector('[data-phase="done"], [data-phase="failed"]'),
    null,
    { timeout: 180000 },
  );

/** What the page says went wrong. */
export const trouble = async (page) =>
  (await page.locator(".fault, .row.failed .meta").allTextContents()).join(" ");

/** What the page says changed, in full. */
export async function changes(page) {
  const more = page.locator(".changes button");
  if (await more.count()) await more.click();
  return (await page.locator(".changes, .fault").allTextContents()).join(" ");
}

/** A row for each file, in order; a group's own row isn't one. */
export async function rows(page) {
  const out = [];
  for (const row of await page.locator("[data-row]").all()) {
    if (!(await row.locator(".meta [aria-expanded]").count())) out.push(row);
  }
  return out;
}

/** Put files on an empty bench and choose what they become. */
export async function place(page, files, to) {
  const empty = () => document.body.dataset.view === "start";
  if (!(await page.evaluate(empty))) await link(page, "Start again").click();
  await page.waitForFunction(empty);
  await page.setInputFiles("#picker", files);
  await page.waitForSelector(files.length > 1 ? "[data-row]" : "#stage .pick");
  const closed = page.locator("#list").getByRole("button", { name: "Show all" });
  while (await closed.count()) await closed.first().click();
  if (!to) return;
  if (files.length > 1) {
    for (const row of await rows(page)) await row.locator("select").selectOption(to);
  } else {
    await page.locator(".pick .word").click();
    await page.locator(".case-all .types").getByRole("button", { name: to, exact: true }).click();
  }
}

/** Close the formats, once they have the focus that Escape needs. */
export async function shut(page) {
  await page.waitForFunction(() => document.activeElement.closest(".case-all"));
  await page.keyboard.press("Escape");
}

/** Convert files on an empty bench; resolves to what Save would save for each. */
export async function convert(page, files, to) {
  if (!(await main(page).count())) return convert_before(page, files, to);
  await place(page, files, to);
  await main(page).click();
  await finished(page);
  if (files.length === 1) {
    if (await page.locator(".fault").count()) return [{ failed: await trouble(page) }];
    return [await saved(page, () => main(page).click())];
  }
  const out = [];
  for (const row of await rows(page)) {
    const take = row.locator(".take");
    if (await take.count()) out.push(await saved(page, () => take.click()));
    else out.push({ failed: await row.textContent() });
  }
  return out;
}

/** The same in the interface that this one replaced, which a returning
 *  visitor may still have open. */
async function convert_before(page, files, to) {
  const before = await page.locator(".row").count();
  const added = async () => (await page.$$(".row")).slice(before);
  await page.setInputFiles("input[type=file]", files);
  await page.waitForFunction((n) => document.querySelectorAll(".row").length > n, before);
  if (to) for (const row of await added()) await (await row.$("select")).selectOption(to);
  await page.click(".btn-main");
  await page.waitForFunction(
    () => !document.querySelector(".is-busy, .progress") && document.querySelector(".status")?.textContent,
    null,
    { timeout: 180000 },
  );
  const out = [];
  for (const row of await added()) {
    const save = await row.$("button[title=Save]");
    out.push(save ? await saved(page, () => save.click()) : { failed: await row.textContent() });
  }
  return out;
}

export function check(ok, what) {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) process.exitCode = 1;
}
