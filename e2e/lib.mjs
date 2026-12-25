import { chromium } from "playwright-core";

export const browser = () =>
  chromium.launch({
    executablePath: process.env.CHROME,
    channel: process.env.CHROME ? undefined : "chrome",
  });

/** Collect whatever the page complains about. */
export function listen(page) {
  const said = [];
  page.on("console", (m) => m.type() === "error" && said.push(m.text()));
  page.on("pageerror", (e) => said.push(String(e)));
  return said;
}

export const started = (page) =>
  page.waitForFunction(() => !document.querySelector("#boot") && document.querySelector("#converter"), null, { timeout: 30000 });

/** Poll an async question; `waitForFunction` takes a pending promise as a yes. */
export async function until(page, ask, arg, ms = 30000) {
  for (const end = Date.now() + ms; Date.now() < end; await page.waitForTimeout(100)) {
    if (await page.evaluate(ask, arg)) return;
  }
  throw new Error(`still not true after ${ms} ms: ${ask}`);
}

/** Add files and convert them; resolves to what Save would save for each of
 *  them, leaving out files that were there before. */
export async function convert(page, files, to) {
  const before = await page.locator(".row").count();
  const added = async () => (await page.$$(".row")).slice(before);
  await page.setInputFiles("input[type=file]", files);
  await page.waitForFunction((n) => document.querySelectorAll(".row").length > n, before);
  if (to) for (const row of await added()) await (await row.$("select")).selectOption(to);
  await page.click(".btn-main");
  await page.waitForFunction(() => !document.querySelector(".is-busy, .progress") && document.querySelector(".status")?.textContent, null, { timeout: 180000 });
  const out = [];
  for (const row of await added()) {
    const save = await row.$("button[title=Save]");
    if (!save) {
      out.push({ failed: await row.textContent() });
      continue;
    }
    const [download] = await Promise.all([page.waitForEvent("download"), save.click()]);
    const chunks = [];
    for await (const c of await download.createReadStream()) chunks.push(c);
    out.push({ name: download.suggestedFilename(), bytes: Buffer.concat(chunks) });
  }
  return out;
}

export function check(ok, what) {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) process.exitCode = 1;
}
