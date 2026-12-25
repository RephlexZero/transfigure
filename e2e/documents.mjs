// PDFs and the fonts they need. Usage: npm run e2e:documents -- [site]
import { browser, check, convert, listen, started, until } from "./lib.mjs";
import { serve } from "./serve.mjs";

const site = await serve(process.argv[2] ?? "dist");
const chrome = await browser();
const md = (name, body) => ({ name, mimeType: "text/markdown", buffer: Buffer.from(body) });
const is_pdf = (out) => out?.bytes?.subarray(0, 5).toString() === "%PDF-";
const fonts = () => site.asked.filter((a) => /\.(ttf|otf)$/.test(a.path)).map((a) => a.path.slice(3).split("-Regular")[0]);

try {
  {
    const context = await chrome.newContext({ serviceWorkers: "block" });
    const page = await context.newPage();
    const said = listen(page);
    await page.goto(site.url);
    await started(page);
    check(fonts().length === 0, "no font is fetched before a document needs one");
    const [plain] = await convert(page, [md("plain.md", "Hello.\n")], "pdf");
    check(is_pdf(plain) && fonts().join() === "LiberationSans", `plain text needs one font: ${fonts()}`);
    const [arabic] = await convert(page, [md("arabic.md", "# مرحبا\n\nHello, наш мир.\n")], "pdf");
    check(is_pdf(arabic) && fonts().includes("TransfigureArabic"), `another script fetches its own: ${fonts()}`);
    check(said.length === 0, `no console errors ${said.join(" | ")}`);
    await context.close();
  }

  {
    const context = await chrome.newContext();
    let page = await context.newPage();
    await page.goto(site.url);
    await started(page);
    const usual = () => page.evaluate(async () => {
      const kept = [];
      for (const n of await caches.keys())
        for (const r of await (await caches.open(n)).keys()) kept.push(new URL(r.url).pathname);
      return kept.filter((f) => /\.(ttf|otf)$/.test(f)).map((f) => f.slice(3).replace(/-[0-9a-f]{16}\..*/, "")).sort();
    });
    await until(page, async () => {
      for (const n of await caches.keys())
        for (const r of await (await caches.open(n)).keys()) if (r.url.includes("LiberationSans-Regular")) return true;
      return false;
    });
    await until(page, async () => (await Promise.all((await caches.keys()).map(async (n) => (await (await caches.open(n)).keys()).map((r) => r.url)))).flat().some((u) => /\/xml-|\/webp-/.test(u)));
    const before = await usual();
    check(before.every((f) => f.startsWith("LiberationSans-")), `only the usual fonts are kept unasked: ${before}`);
    await convert(page, [md("greek.md", "日本語です\n")], "pdf");
    await context.setOffline(true);
    await page.close();
    page = await context.newPage();
    await page.goto(site.url);
    await started(page);
    const [plain, again] = await convert(page, [md("plain.md", "Hello **there**.\n"), md("again.md", "また日本語です\n")], "pdf");
    check(is_pdf(plain) && is_pdf(again), "writes PDFs offline, in scripts met before");
    const [thai] = await convert(page, [md("thai.md", "สวัสดี\n")], "pdf");
    const why = await page.locator(".problem").first().textContent();
    check(thai.failed && /couldn’t be downloaded/.test(why), `says when a font can't be fetched: ${why}`);
    await context.setOffline(false);
    await page.getByRole("button", { name: "Try again" }).click();
    await page.locator(".row", { hasText: "thai.md" }).locator("button[title=Save]").waitFor({ timeout: 15000 });
    check(true, "and writes it once it can");
    await context.close();
  }
} finally {
  await chrome.close();
  site.close();
}
