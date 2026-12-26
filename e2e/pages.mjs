// The everyday PDF jobs. Usage: npm run e2e:pages -- [site]
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { browser, changes, check, finished, listen, main, place, saved, started, trouble } from "./lib.mjs";
import { pdf, read } from "./pdf.mjs";
import { serve } from "./serve.mjs";

const root = process.argv[2] ?? "dist";
const site = await serve(root);
const chrome = await browser();
const DESK = { viewport: { width: 1440, height: 900 }, reducedMotion: "reduce", serviceWorkers: "block" };
const PHONE = { ...DESK, viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };
const manifest = JSON.parse(readFileSync(join(root, "index.html"), "utf8").match(/id="manifest">(.*?)<\/script>/)[1]);
const guide = "crates/site/samples/Harbour walk.pdf";
const locked = "e2e/files/userpw.pdf";

async function visit(path = "", options = DESK) {
  const context = await chrome.newContext(options);
  const page = await context.newPage();
  const said = listen(page);
  const asked = [];
  page.on("request", (r) => asked.push(new URL(r.url()).pathname));
  context.on("request", (r) => asked.push(new URL(r.url()).pathname));
  await page.goto(site.url + path);
  await started(page);
  return { context, page, said, asked };
}

const leaf = (page, n) => page.locator(`#leaf-${n - 1}`);
const tool = (page, name) => page.locator(".hold").getByRole("button", { name, exact: true });
const order = (page) => page.locator(".page").evaluateAll((all) => all.sort((a, b) => a.id.slice(5) - b.id.slice(5)).map((p) => `${p.getAttribute("aria-label")}`.replace(/Page (\d+)(?: of (\w).pdf)?/, "$2$1")));
const makes = async (page) => {
  await main(page).click();
  await finished(page);
  return saved(page, () => main(page).click());
};
const words = (bytes) => read(bytes).map(([w, turn]) => w + (turn ? `@${turn}` : "")).join(" ");
const fetched = (asked, engine) => asked.includes(manifest.engines[engine].wasm);

async function merge() {
  const { context, page, said, asked } = await visit("merge-pdf");
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), main(page).click()]);
  await chooser.setFiles([pdf("a", 3), pdf("b", 2)]);
  await page.waitForSelector(".page");
  check((await main(page).textContent()) === "Make one .pdf", "two PDFs are made one");
  const out = await makes(page);
  check(words(out.bytes) === "a1 a2 a3 b1 b2", `every page is there, in order: ${words(out.bytes)}`);
  check(!fetched(asked, "paper"), "and nothing that draws pages was fetched for it");

  await leaf(page, 4).click();
  await page.waitForSelector(".page img");
  check(fetched(asked, "paper"), "picking a page fetches what draws it");
  await page.keyboard.press("Shift+ArrowLeft");
  await page.keyboard.press("Shift+ArrowLeft");
  check((await order(page)).join(" ") === "a1 b1 a2 a3 b2", `Shift and an arrow move a page, however fast: ${await order(page)}`);
  const held = await page.evaluate(() => document.getElementById(document.activeElement.getAttribute("aria-activedescendant"))?.getAttribute("aria-label"));
  check(/Page 1 of b/.test(held), `and focus stays with it: ${held}`);
  await page.keyboard.press("r");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Delete");
  const moved = await makes(page);
  check(words(moved.bytes) === "a1 b1@90 a3 b2", `a page is moved, turned and left out by keys alone: ${words(moved.bytes)}`);

  await tool(page, "Put them back").click();
  check((await order(page)).join(" ") === "a1 a2 a3 b1 b2", "the pages can be put back");
  await leaf(page, 1).click();
  await page.locator(".hold input").fill("4");
  await page.locator(".hold input").press("Enter");
  await tool(page, "Later").click();
  await tool(page, "Turn").click();
  await leaf(page, 1).click();
  await tool(page, "Leave out").click();
  const typed = await makes(page);
  check(words(typed.bytes) === "a3 b1 b2 a1@90", `a number and the buttons do the same: ${words(typed.bytes)}`);

  await tool(page, "Put them back").click();
  await leaf(page, 5).dragTo(leaf(page, 1));
  const dragged = await makes(page);
  check(words(dragged.bytes) === "b2 a1 a2 a3 b1", `and so does dragging: ${words(dragged.bytes)}`);
  check(said.length === 0, `nothing in the console ${said.join(" | ")}`);
  await context.close();
}

/** Files that arrive without the button being pressed first. */
async function handed() {
  for (const how of ["picker", "paste"]) {
    const { context, page, said } = await visit("merge-pdf");
    if (how === "picker") await page.locator("#picker").setInputFiles([pdf("a", 1), pdf("b", 1)]);
    else {
      await page.evaluate(([a, b]) => {
        const clipboardData = new DataTransfer();
        for (const { name, bytes } of [a, b]) clipboardData.items.add(new File([new Uint8Array(bytes)], name));
        dispatchEvent(new ClipboardEvent("paste", { clipboardData }));
      }, [pdf("a", 1), pdf("b", 1)].map(({ name, buffer }) => ({ name, bytes: [...buffer] })));
    }
    await page.waitForSelector(".page");
    check((await main(page).textContent()) === "Make one .pdf", `two PDFs by ${how} alone are made one: ${await main(page).textContent()}`);
    check(said.length === 0, `nothing in the console ${said.join(" | ")}`);
    await context.close();
  }
}

async function split() {
  const { context, page, said } = await visit();
  await place(page, [pdf("a", 3)], "pdf");
  await page.locator(".say select").first().selectOption({ label: "a PDF for every page" });
  await page.waitForSelector(".page");
  check((await main(page).textContent()) === "Split into 3 files", `the button counts them: ${await main(page).textContent()}`);
  const zip = await makes(page);
  const names = [...zip.bytes.toString("latin1").matchAll(/PK\x01\x02.{42}(a - page \d\.pdf)/gs)].map((m) => m[1]);
  check(names.join() === "a - page 1.pdf,a - page 2.pdf,a - page 3.pdf", `a PDF for every page: ${names}`);
  check(said.length === 0, `nothing in the console ${said.join(" | ")}`);
  await context.close();
}

async function compress() {
  const { context, page, said } = await visit("compress-pdf");
  const before = readFileSync(guide).length;
  await place(page, [guide], "pdf");
  check((await main(page).textContent()) === "Make it smaller", "a PDF by itself is made smaller");
  const out = await makes(page);
  check(out.bytes.length < before / 2, `${before} bytes become ${out.bytes.length}`);
  check(read(out.bytes).length === 3, "with every page");
  await place(page, [pdf("a", 1), pdf("b", 2)], "pdf");
  const zip = await makes(page);
  check(/\.zip$/.test(zip.name), `several stay apart on this page: ${zip.name}`);
  check(said.length === 0, `nothing in the console ${said.join(" | ")}`);
  await context.close();
}

async function password() {
  const { context, page, said } = await visit();
  await place(page, [locked], "pdf");
  await main(page).click();
  await finished(page);
  check(/locked/.test(await trouble(page)), `a locked PDF says so: ${await trouble(page)}`);
  const box = page.locator(".fault input[type=password]");
  await box.fill("wrong");
  await box.press("Enter");
  await page.waitForFunction(() => /didn’t|isn’t|not/.test(document.querySelector(".fault")?.textContent ?? ""));
  check(true, `and a wrong password: ${await trouble(page)}`);
  await box.fill("x");
  await box.press("Enter");
  await page.waitForSelector(".page");
  await main(page).click();
  await page.waitForSelector("[data-phase=done]");
  const note = await changes(page);
  const out = await saved(page, () => main(page).click());
  check(!out.bytes.includes("/Encrypt") && read(out.bytes).length === 1 && /no password/.test(note), `the right one opens it, and the copy has none: ${note}`);
  const kept = await page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }, document.cookie, location.href]));
  check(!/"x"|password/i.test(kept), "the password is stored nowhere");
  await place(page, [locked], "pdf");
  await main(page).click();
  await finished(page);
  check(/locked/.test(await trouble(page)), "and is asked for again next time");
  check(said.length === 0, `nothing in the console ${said.join(" | ")}`);
  await context.close();
}

async function pictures() {
  const { context, page, said } = await visit("pdf-to-jpg");
  await place(page, [guide], "jpg");
  await page.waitForSelector(".page img");
  await leaf(page, 2).click();
  await page.keyboard.press("Delete");
  const zip = await makes(page);
  const text = zip.bytes.toString("latin1");
  const names = [...text.matchAll(/PK\x01\x02.{42}(.*?\.jpg)/gs)].map((m) => m[1]);
  check(names.join() === "Harbour walk - page 1.jpg,Harbour walk - page 3.jpg", `only the pages that were wanted: ${names}`);
  const sizes = [...text.matchAll(/\xff\xc0\x00\x11\x08(..)(..)/gs)].map((m) => [m[2], m[1]].map((s) => s.charCodeAt(0) * 256 + s.charCodeAt(1)).join("×"));
  check(sizes.join() === "1654×2339,1654×2339", `at 200 dots an inch: ${sizes}`);
  check(said.length === 0, `nothing in the console ${said.join(" | ")}`);
  await context.close();
}

async function phone() {
  const { context, page, said } = await visit("", PHONE);
  await place(page, [pdf("a", 6), pdf("b", 4)], "pdf");
  await leaf(page, 3).click();
  await page.waitForTimeout(400);
  const { wide, cut, small } = await page.evaluate(() => {
    const [hold, pages] = [document.querySelector(".hold"), document.querySelector(".pages")].map((e) => e.getBoundingClientRect());
    const all = [...document.querySelectorAll(".page")].map((p) => p.getBoundingClientRect());
    return {
      wide: document.documentElement.scrollWidth - innerWidth,
      cut: all.filter((p) => p.bottom > pages.bottom + 1 || p.bottom > hold.top + 1).length,
      small: [...document.querySelectorAll(".hold button")].filter((b) => b.getBoundingClientRect().height < 44).length,
    };
  });
  check(wide <= 0 && cut === 0 && small === 0, `ten pages and their buttons fit on a phone: ${wide} too wide, ${cut} cut off, ${small} small buttons`);
  await tool(page, "Turn").click();
  const out = await makes(page);
  check(words(out.bytes) === "a1 a2 a3@90 a4 a5 a6 b1 b2 b3 b4", `and work: ${words(out.bytes)}`);
  check(said.length === 0, `nothing in the console ${said.join(" | ")}`);
  await context.close();
}

try {
  for (const step of [merge, handed, split, compress, password, pictures, phone]) {
    console.log(step.name);
    await step();
  }
} finally {
  await chrome.close();
  site.close();
}
