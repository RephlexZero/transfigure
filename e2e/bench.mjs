// The page as someone uses it: one button that stays put, focus that is never
// lost, and an answer for every file. Usage: npm run e2e:bench -- [site]
import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { browser, check, finished, link, listen, main, place, rows, saved, started, until, shut } from "./lib.mjs";
import { serve } from "./serve.mjs";

const site = await serve(process.argv[2] ?? "dist");
const chrome = await browser();
const folder = "crates/site/samples";
const file = (path) => ({ name: basename(path), mimeType: "", buffer: readFileSync(path) });
const sample = (name) => file(`${folder}/${name}`);
const photos = Array.from({ length: 12 }, (_, i) => sample(`IMG_${2041 + i}.heic`));
const mixed = [
  ...photos,
  ...["Choir rehearsal.m4a", "Allotment minutes.docx", "Seed order.csv", "Pier.jpg", "Open day.pdf"].map(sample),
];
const text = (name, body) => ({ name, mimeType: "", buffer: Buffer.from(body) });
const DESK = { viewport: { width: 1440, height: 900 } };
const PHONE = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, deviceScaleFactor: 2 };

async function visit(options = DESK, { path = "", before = () => {} } = {}) {
  const context = await chrome.newContext({ serviceWorkers: "block", reducedMotion: "reduce", ...options });
  const page = await context.newPage();
  const said = listen(page);
  await before(page);
  await page.goto(site.url + path);
  await started(page);
  return { page, context, said };
}

const box = (page, selector) =>
  page.evaluate((selector) => {
    const all = document.querySelectorAll(selector);
    const seen = [...all].map((e) => e.getBoundingClientRect()).filter((r) => r.width && r.height);
    const r = seen[0];
    return r && [r.x, r.y, r.width, r.height].map(Math.round);
  }, selector);
const near = (a, b, by = 2) => a && a.every((v, i) => b[i] === null || Math.abs(v - b[i]) <= by);
const same = async (page, what, selector, want) => {
  const got = await box(page, selector);
  check(near(got, want), `${what}: ${got} for ${want.map((v) => v ?? "any")}`);
};
const view = (page) => page.evaluate(() => document.querySelector("#main-btn").textContent.trim());

/** What has focus, and whether anything lies over it. */
const focus = (page) =>
  page.evaluate(() => {
    const e = document.activeElement;
    const r = e.getBoundingClientRect();
    const [x, y] = [r.x + r.width / 2, r.y + r.height / 2];
    const top = document.elementFromPoint(x, y);
    const name = `${e.tagName}${e.id ? `#${e.id}` : ""} ${(e.getAttribute("aria-label") ?? e.textContent).trim().slice(0, 40)}`;
    const free = top && (e.contains(top) || top.contains(e) || top.closest("label")?.contains(e));
    return { name, lost: e === document.body, hidden: !free };
  });

async function boxes() {
  const first = { blue: "#hero-plates .plate-in", red: "#hero-plates .plate-out" };
  const one = { blue: "#stage .spot.pic", red: "#stage .reds .plate-out" };
  const tall = {
    name: "tall.png",
    mimeType: "image/png",
    buffer: Buffer.from(await tall_picture(), "base64"),
  };
  const sizes = [
    [
      "1440 by 900", DESK, [832, 277, 567, 76],
      { title: [832, 84, 567, 137], blue: [0, 0, 792, 522], red: [547, 415, 894, 485] },
      { blue: [0, 72, 648, 486], red: [518, 415, 923, 485] },
      { blue: [0, 72, 425, 567], red: [367, 415, 1074, 485] },
      { blue: [0, 72, 420, 567], red: [362, 415, 1079, 485] },
      { blue: [0, 72, 792, 457], red: [360, 448, 433, 452] },
    ],
    [
      "390 by 844", PHONE, [16, 770, 358, 64],
      { title: [16, 462, 358, 77], blue: [0, 0, 335, 253], red: [78, 175, 313, 262] },
      { title: [16, 490, 358, 40], blue: [0, 60, 335, 252], red: [105, 268, 286, 204] },
      null, null,
      { title: [16, 220, 358, 39], blue: [0, 60, 218, 126], red: [184, 86, 207, 120] },
    ],
  ];
  for (const [size, options, button, start, wide, high, leaf, many] of sizes) {
    const { page, context, said } = await visit(options);
    const at = async (state, want, parts) => {
      await page.waitForTimeout(500);
      await same(page, `${size}, ${state}, button`, "#main-btn", button);
      if (want?.title) await same(page, `${size}, ${state}, title`, "#title", want.title);
      if (want?.blue) await same(page, `${size}, ${state}, blue`, parts.blue, want.blue);
      if (want?.red) await same(page, `${size}, ${state}, red`, parts.red, want.red);
    };
    await at("first screen", start, first);
    await place(page, [sample("Red boat.heic")]);
    await page.waitForSelector("#stage canvas, #stage .duo");
    await at("one photo", wide, one);
    await main(page).click();
    await finished(page);
    await at("its result", null);
    await place(page, [tall]);
    await page.waitForSelector("#stage canvas, #stage .duo");
    await at("a tall photo", high, one);
    await place(page, [sample("Allotment minutes.docx")]);
    await page.waitForSelector("#stage .leaf");
    await at("a document", leaf, one);
    await place(page, [text("Mystery.xyz", "\x01\x02\x03 nothing known")]);
    await at("an unknown file", null);
    await place(page, mixed);
    await page.waitForFunction(() => document.querySelectorAll("#stage .duo").length > 8);
    await at("17 files", many, one);
    await main(page).click();
    await finished(page);
    await page.waitForTimeout(500);
    const [x, y, , h] = button;
    await same(page, `${size}, 17 done, button beside the archive choice`, "#main-btn", [x, y, null, h]);
    await link(page, "Start again").click();
    await at("cleared", null);
    check(said.length === 0, `no console errors ${said.join(" | ")}`);
    await context.close();
  }
}

async function tall_picture() {
  const page = await (await chrome.newContext()).newPage();
  return page.evaluate(() => {
    const canvas = Object.assign(document.createElement("canvas"), { width: 600, height: 800 });
    const pen = canvas.getContext("2d");
    pen.fillStyle = "#789";
    pen.fillRect(0, 0, 600, 500);
    return canvas.toDataURL("image/png").split(",")[1];
  });
}

async function keys() {
  const { page, context } = await visit();
  const lost = [];
  const look = async (when) => {
    await page.waitForTimeout(120);
    const f = await focus(page);
    if (f.lost || f.hidden) lost.push(`${when}: ${f.name}${f.hidden ? " is covered" : ""}`);
    return f.name;
  };
  const press = async (key, when = key) => {
    await page.keyboard.press(key);
    return look(when);
  };
  /** Tab until something with this name has focus. */
  const reach = async (name) => {
    for (let i = 0; i < 80; i++) if ((await press("Tab", `tab to ${name}`)).includes(name)) return;
    lost.push(`never reached ${name}`);
  };
  await press("Tab", "first tab");
  check((await press("Enter", "skip link")).includes("Choose files"), "the skip link leads to the button");
  const chooser = page.waitForEvent("filechooser");
  await page.keyboard.press("Enter");
  await (await chooser).setFiles([sample("Pier.jpg"), sample("Seed order.csv"), text("huge.csv", `a,b\n${"1,2\n".repeat(900000)}`)]);
  await page.waitForSelector("[data-row]");
  await look("files added");
  await reach("Converting to");
  await press("Enter", "open the formats");
  await press("Escape", "close the formats");
  await press("Enter", "open again");
  await press("Tab", "in the formats");
  await press("Enter", "pick a format");
  await page.evaluate(() => document.querySelector("#main-btn").focus());
  await press("Enter", "convert");
  await until(page, () => document.querySelector("#main-btn").dataset.state === "busy");
  await press("Enter", "stop");
  await until(page, () => document.querySelector("#main-btn").dataset.state !== "busy");
  await look("stopped");
  await reach("Remove huge.csv");
  await press("Enter", "remove");
  await page.evaluate(() => document.querySelector("#main-btn").focus());
  if ((await view(page)).startsWith("Convert")) await press("Enter", "convert the rest");
  await finished(page);
  await look("finished");
  const { name } = await saved(page, () => page.keyboard.press("Enter"));
  check(/\.zip$/.test(name), `Enter saves all of them: ${name}`);
  await reach("Start again");
  await press("Enter", "clear");
  await reach("Bring back 2 files");
  await press("Enter", "undo");
  check((await rows(page)).length === 2, "clearing can be undone");
  await reach("Remove");
  await press("Enter", "remove one of two");
  await reach("Start again");
  await press("Enter", "clear again");
  check(lost.length === 0, `focus is always somewhere to be seen: ${lost.join(" | ")}`);
  await context.close();
}

async function bad_files() {
  const { page, context, said } = await visit();
  const pier = sample("Pier.jpg").buffer;
  await place(page, [
    { name: "empty.png", mimeType: "image/png", buffer: Buffer.alloc(0) },
    text("renamed.jpg", "This was never a picture.\n"),
    { name: "cut.jpg", mimeType: "image/jpeg", buffer: pier.subarray(0, pier.length * 0.6) },
    file("e2e/files/scan.pdf"),
    file("e2e/files/userpw.pdf"),
    text("mystery.xyz", Buffer.from(Array.from({ length: 400 }, (_, i) => (i * 7919) % 251))),
    sample("Seed order.csv"),
    sample("Red boat.heic"),
  ]);
  const said_of = {};
  await main(page).click();
  await finished(page);
  for (const row of await rows(page)) {
    const name = await row.locator(".name").textContent();
    const meta = await row.locator(".meta").textContent();
    said_of[name] = `${meta} [${await row.getAttribute("data-phase")}]`;
  }
  const words = Object.entries(said_of).map(([n, w]) => `${n}: ${w}`).join("\n     ");
  const bad = Object.entries(said_of).filter(([n]) => !/Seed|Red/.test(n)).map(([, w]) => w);
  check(new Set(bad).size === 6, `each bad file has its own words:\n     ${words}`);
  check(/empty/.test(said_of["empty.png"]) && /missing/.test(said_of["cut.jpg"]), "an empty file and a cut one say so");
  check(/password/.test(said_of["userpw.pdf"]) && /scan|words/.test(said_of["scan.pdf"]), "a locked PDF and a scan say so");
  const good = Object.entries(said_of).filter(([, w]) => w.includes("[done]"));
  check(good.length >= 2, `and the others finish: ${good.map(([n]) => n)}`);
  const status = await page.evaluate(() => document.querySelector("#status").textContent);
  check(status.length > 0, `the end is said once: ${status}`);
  check(said.length === 0, `no console errors ${said.join(" | ")}`);

  await place(page, [{ name: "cut.jpg", mimeType: "image/jpeg", buffer: pier.subarray(0, pier.length * 0.6) }]);
  await main(page).click();
  await page.waitForSelector(".fault");
  const label = await view(page);
  await main(page).click();
  await page.locator('#main-btn[data-state="save"]').waitFor();
  check(/^Convert the top \d+%$/.test(label), `a cut photo offers what is there: ${label}`);
  await context.close();
}

async function thousand() {
  const { page, context } = await visit({ ...DESK, reducedMotion: "no-preference" });
  const out = await page.evaluate(async () => {
    const files = Array.from({ length: 1000 }, (_, i) => new File([`a,b\n${i},2\n`], `t${i}.csv`));
    const data = new DataTransfer();
    for (const f of files) data.items.add(f);
    const tasks = [];
    new PerformanceObserver((l) => tasks.push(...l.getEntries().map((e) => Math.round(e.duration)))).observe({ type: "longtask" });
    const from = performance.now();
    dispatchEvent(new DragEvent("dragenter", { dataTransfer: data, bubbles: true, cancelable: true }));
    dispatchEvent(new DragEvent("drop", { dataTransfer: data, bubbles: true, cancelable: true }));
    const says = () => document.querySelector("#title").textContent + document.querySelector("#flood-how").textContent;
    const at_drop = says();
    while (says() === at_drop) await new Promise(requestAnimationFrame);
    const first = Math.round(performance.now() - from);
    while (!/^1000 files/.test(document.querySelector("#title").textContent)) await new Promise(requestAnimationFrame);
    await new Promise((ok) => setTimeout(ok, 1500));
    return { first, all: document.querySelector("#title").textContent, tasks };
  });
  check(out.first <= 200, `1,000 dropped files show after ${out.first} ms: ${out.all}`);
  check(Math.max(0, ...out.tasks) <= 50, `and no task holds the page for over 50 ms: ${out.tasks}`);
  await context.close();
}

async function choices() {
  const { page, context } = await visit();
  const kept = () => page.evaluate(() => JSON.stringify({ ...localStorage }));
  const asks = () =>
    page.evaluate(() => {
      const e = new Event("beforeunload", { cancelable: true });
      dispatchEvent(e);
      return e.defaultPrevented;
    });
  await place(page, [sample("Pier.jpg")]);
  await page.waitForTimeout(300);
  const before = await kept();
  await page.locator(".say select").first().selectOption({ index: 1 });
  check((await kept()) === before, "a picture size chosen for this batch isn't remembered");
  check(!(await asks()), "leaving with nothing done asks nothing");
  await main(page).click();
  await finished(page);
  check(await asks(), "leaving with an unsaved result asks");
  await saved(page, () => main(page).click());
  await page.waitForTimeout(200);
  check(!(await asks()), "and not once it is saved");

  await place(page, mixed);
  const first = await kept();
  await page.locator(".all select").selectOption({ index: 1 });
  check((await kept()) === first, "nor is a format for everything");
  await link(page, "Start again").click();
  await context.close();

  const landing = await visit(DESK, { path: "png-to-jpg" });
  const chooser = landing.page.waitForEvent("filechooser");
  await main(landing.page).click();
  await (await chooser).setFiles([sample("Plot plan.png")]);
  await landing.page.waitForSelector("#stage .pick");
  const label = await view(landing.page);
  const saves = await landing.page.evaluate(() => JSON.stringify({ ...localStorage }));
  check(label === "Convert to .jpg" && !saves.includes("png"), `a conversion page chooses its own and remembers nothing: ${label} ${saves}`);
  await landing.context.close();
}

async function speaks_once() {
  const { page, context } = await visit();
  await place(page, photos.slice(0, 6));
  await page.evaluate(() => {
    globalThis.spoken = [];
    for (const e of document.querySelectorAll("[role=status], [aria-live]")) {
      new MutationObserver(() => e.textContent && spoken.push(e.textContent)).observe(e, { childList: true, subtree: true, characterData: true });
    }
  });
  await main(page).click();
  await finished(page);
  await page.waitForTimeout(500);
  const spoken = await page.evaluate(() => spoken);
  check(new Set(spoken).size <= 2, `a batch speaks at its start and its end, not for each file: ${[...new Set(spoken)].join(" | ")}`);
  await context.close();
}

async function widths() {
  const sizes = [[320, 700], [375, 667], [390, 844], [820, 1180], [844, 390], [1024, 768], [1366, 650], [1440, 900], [2200, 1300], [360, 225]];
  const wide = [];
  for (const path of ["", "heic-to-jpg", "licences"]) {
    for (const [width, height] of sizes) {
      const context = await chrome.newContext({ viewport: { width, height }, serviceWorkers: "block", reducedMotion: "reduce" });
      const page = await context.newPage();
      await page.goto(site.url + path);
      if (path !== "licences") await started(page);
      const over = async (state) => {
        const [has, room] = await page.evaluate(() => [document.documentElement.scrollWidth, document.documentElement.clientWidth]);
        if (has <= room) return;
        const what = await page.evaluate(() => {
          const over = [...document.querySelectorAll("main *, footer *, header *")].filter((e) => e.getBoundingClientRect().right > innerWidth + 1);
          return over.slice(0, 3).map((e) => `${e.tagName}.${e.className}#${e.id}`).join(", ");
        });
        wide.push(`${path || "home"} ${state} ${width}: ${has} ${what}`);
      };
      await over("start");
      if (!path) {
        await place(page, mixed);
        await page.waitForTimeout(200);
        await over("files");
        await place(page, [text("A_very-long.name".repeat(12) + ".csv", "a\n1\n")]);
        await over("long name");
        await page.locator(".pick .word").click();
        await over("formats");
        await shut(page);
        await place(page, ["crates/converter/tests/fixtures/image.jpg"]);
        await page.locator(".pick .word").click();
        const first = page.locator(".case-all .types button").first();
        const tops = new Set();
        for (const other of await page.locator(".case-all .types button").all()) {
          await other.hover();
          tops.add((await first.boundingBox()).y);
        }
        // A window too short for them all scrolls instead.
        if (tops.size > 1 && height > 300) wide.push(`${width}: the formats move under the pointer`);
        await shut(page);
      }
      await page.addStyleTag({ content: "html{font-size:200%!important}" }).catch(() => {});
      await page.evaluate(() => (document.documentElement.style.fontSize = "200%"));
      await over("text at 200%");
      await context.close();
    }
  }
  check(wide.length === 0, `nothing scrolls sideways or moves under the pointer at ${sizes.length} sizes: ${wide.join(" | ")}`);
}

async function typing() {
  const { page, context } = await visit();
  await page.evaluate(() => {
    const data = new DataTransfer();
    data.items.add(new File(["name,n\nFern,4\n"], "Pasted.csv"));
    dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true }));
  });
  await page.waitForSelector("#stage .pick");
  const pasted = await page.locator("#title").textContent();
  await place(page, [sample("Pier.jpg")]);
  await page.locator(".pick .word").click();
  // The picker takes the focus a frame after it opens.
  await page.waitForFunction(() => document.activeElement.closest(".case-all"));
  await page.fill("#typed", "webp 40 KB");
  await page.keyboard.press("Enter");
  const label = await view(page);
  await main(page).click();
  await finished(page);
  const out = await saved(page, () => main(page).click());
  check(pasted.length > 0 && out.bytes.length <= 40_000 && out.name.endsWith(".webp"), `a typed format and limit are kept: ${label}, ${out.name}, ${out.bytes.length} bytes, after pasting ${pasted}`);
  await context.close();
}

const all = { boxes, keys, bad_files, thousand, choices, speaks_once, widths, typing };
try {
  for (const name of process.argv[3]?.split(",") ?? Object.keys(all)) {
    console.log(`\n# ${name}`);
    await all[name]();
  }
} finally {
  await chrome.close();
  site.close();
}
