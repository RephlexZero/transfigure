// Videos, in the build that has them: cargo video, then npm run e2e:video.
// Needs ffmpeg and ffprobe, which check every result independently.
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { browser, changes, check, convert, finished, link, listen, main, place, saved, started, trouble, until } from "./lib.mjs";
import { long, make } from "./clips.mjs";
import { serve } from "./serve.mjs";

const only = process.argv.slice(2).filter((a) => !a.startsWith("--"));
const clips = resolve(process.env.CLIPS ?? "target/clips");
const out = resolve("target/video-out");
mkdirSync(out, { recursive: true });
make(clips);
const clip = (name) => join(clips, name);
const site = await serve("dist-video");
const chrome = await browser();
const context = await chrome.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: "reduce", serviceWorkers: "block" });
const page = await context.newPage();
const said = listen(page);
if (process.env.WHY) page.on("console", (m) => console.log("    ", m.text()));
const asked = [];
context.on("request", (r) => asked.push(r.url()));
await page.goto(site.url);
await started(page);

const run = (tool, args) => execFileSync(tool, args, { maxBuffer: 1 << 30, stdio: ["ignore", "pipe", "pipe"] });
const probe = (file) => JSON.parse(run("ffprobe", ["-v", "error", "-show_streams", "-show_format", "-of", "json", file]));
const stream = (file, kind) => probe(file).streams.find((s) => s.codec_type === kind);
const hashes = (file, kind) =>
  run("ffprobe", ["-v", "error", "-select_streams", kind, "-show_packets", "-show_data_hash", "md5", "-show_entries", "packet=data_hash", "-of", "csv=p=0", file]).toString().match(/MD5:\w+/g);
const times = (file) =>
  run("ffprobe", ["-v", "error", "-select_streams", "v", "-show_entries", "frame=best_effort_timestamp_time", "-of", "csv=p=0", file]).toString().trim().split("\n").map(parseFloat);
/** The number that the squares at the top of every frame spell. */
const numbers = (file) => {
  const bytes = run("ffmpeg", ["-v", "error", "-i", file, "-an", "-fps_mode", "passthrough", "-vf", "crop=iw/2:iw/24:0:0,scale=12:1:flags=area,format=gray", "-f", "rawvideo", "-"]);
  return Array.from({ length: bytes.length / 12 }, (_, i) => bytes.subarray(i * 12, i * 12 + 12).reduce((n, v, b) => n + (v > 127 ? 2 ** b : 0), 0));
};
/** When each beep starts, in seconds. */
const beeps = (file) => {
  const bytes = run("ffmpeg", ["-v", "error", "-i", file, "-vn", "-af", "aresample=async=1:first_pts=0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"]);
  const sound = new Float32Array(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));
  const starts = [];
  let last = -1e9;
  sound.forEach((v, i) => {
    if (Math.abs(v) < 0.1) return;
    if (i - last > 24000) starts.push(i / 48000);
    last = i;
  });
  return starts;
};
const seconds = (file) => Number(probe(file).format.duration);
const kinds = (file) => probe(file).streams.map((s) => s.codec_name).join("+");
const near = (a, b, by) => Math.abs(a - b) <= by;

const keep = ({ name, bytes, failed }) => {
  if (failed) throw new Error(failed);
  const file = join(out, name);
  writeFileSync(file, bytes);
  return file;
};
const make_one = async () => {
  await main(page).click();
  await finished(page);
  if (await page.locator(".fault").count()) throw new Error(await trouble(page));
  return keep(await saved(page, () => main(page).click()));
};
const to = async (name, format) => keep((await convert(page, [clip(name)], format))[0]);
const choose = (label, option) => page.locator(`select[aria-label="${label}"]`).selectOption({ label: option });
const cut = async (from, until) => {
  for (const [label, time] of [["Start time", from], ["End time", until]]) {
    await page.getByLabel(label, { exact: true }).fill(time);
    await page.getByLabel(label, { exact: true }).press("Enter");
  }
};

const steps = {
  // First, so that what other videos left in memory is not counted.
  async large() {
    const film = long(clips, "large.mov", 420e6);
    const size = statSync(film).size;
    const kept = () => page.evaluate(async () => {
      const files = [];
      for await (const file of (await navigator.storage.getDirectory()).values()) files.push((await file.getFile()).size);
      return files;
    });
    const memory = () => {
      const all = execFileSync("ps", ["-eo", "rss=,args="], { maxBuffer: 1 << 26 }).toString().split("\n");
      return Math.max(...all.filter((l) => l.includes("--type=renderer") && l.includes("playwright")).map((l) => parseInt(l) / 1000));
    };
    await place(page, [film], "mp4");
    await page.waitForTimeout(2000);
    const before = memory();
    let most = 0;
    const timer = setInterval(() => (most = Math.max(most, memory())), 100);
    const start = Date.now();
    await main(page).click();
    await finished(page);
    clearInterval(timer);
    check(!(await page.locator(".fault").count()) && most - before < 300, `${size} bytes in ${Date.now() - start} ms take ${Math.round(most - before)} MB more memory than before`);
    check((await kept()).length === 1, `the result is on disk: ${await kept()}`);
    const [download] = await Promise.all([page.waitForEvent("download"), main(page).click()]);
    const made = join(out, "large.mp4");
    await download.saveAs(made);
    check(hashes(made, "v").length === hashes(film, "v").length && near(seconds(made), seconds(film), 0.1), `and can be saved: ${statSync(made).size} bytes, ${seconds(made)} s`);
    rmSync(made);
    await link(page, "Start again").click();
    await place(page, [clip("silent.mp4")]);
    await page.waitForTimeout(65000);
    check((await kept()).length === 0, `once removed it is gone from the disk: ${await kept()}`);

    await place(page, [film], "mp4");
    await main(page).click();
    await finished(page);
    const there = (await kept()).length;
    page.once("dialog", (d) => d.accept());
    await page.reload();
    await started(page);
    await until(page, async () => {
      for await (const _ of (await navigator.storage.getDirectory()).keys()) return false;
      return true;
    });
    check(there === 1, "and so it is after a reload");
  },

  async copied() {
    const made = await to("camera.mov", "mp4");
    for (const kind of ["v", "a"]) check(hashes(made, kind).join() === hashes(clip("camera.mov"), kind).join(), `.mov to .mp4 carries every ${kind} packet over as it was`);
    const words = await changes(page);
    check(/no quality was lost/.test(words), `and says so: ${words}`);
    check(/private details/i.test(words) && !JSON.stringify(probe(made).format).includes("51.38"), "the place isn’t passed on");
    check(near(beeps(made)[1], beeps(clip("camera.mov"))[1], 0.002), "with the sound where it was");
    for (const [name, format, codecs] of [
      ["film.mkv", "mp4", "h264+ac3"], ["camcorder.ts", "mp4", "h264+aac"], ["screen.webm", "mkv", "vp9+opus"],
      ["iphone.mov", "mp4", "hevc+aac"], ["iphone hdr.mov", "mp4", "hevc+aac"], ["studio.mov", "mkv", "h264+pcm_s16le"], ["sideways.mp4", "mov", "h264+aac"],
    ]) {
      const made = await to(name, format);
      const words = await changes(page);
      const same = hashes(made, "v").length === hashes(clip(name), "v").length;
      check(kinds(made) === codecs && same && near(seconds(made), seconds(clip(name)), 0.1), `${name} to .${format}: ${kinds(made)}, ${seconds(made)} s. ${words}`);
    }
    const turn = stream(join(out, "sideways.mov"), "video").side_data_list?.[0]?.rotation;
    check(Math.abs(turn) === 90, `a sideways video stays marked as such: ${turn}`);
  },

  async smaller() {
    await place(page, [clip("bars.mp4")], "mp4");
    await choose("Picture size", "at 720p");
    const made = await make_one();
    const { width, height, color_space, color_range } = stream(made, "video");
    check(width === 1280 && height === 720, `1080p becomes ${width}×${height}, ${color_space} ${color_range}`);
    const colours = (file) => run("ffmpeg", ["-v", "error", "-i", file, "-frames:v", "1", "-vf", "scale=1280:720:flags=area,crop=1280:300:0:40,scale=64:4:flags=neighbor,format=yuv444p", "-f", "rawvideo", "-"]);
    const [a, b] = [colours(clip("bars.mp4")), colours(made)];
    // Pixels on the edge between two bars are neither one nor the other.
    const off = [...a].map((v, i) => Math.abs(v - b[i])).sort((x, y) => x - y);
    check(off[Math.floor(off.length * 0.9)] <= 4, `every bar keeps its colour within 4 of 255: ${off[Math.floor(off.length * 0.9)]}`);
    const [now, was] = [times(made), times(clip("bars.mp4"))];
    check(now.length === was.length && near(seconds(made), seconds(clip("bars.mp4")), 0.034), `${now.length} frames of ${was.length}, ${seconds(made)} s`);
    check(beeps(made).every((t, i) => near(t, beeps(clip("bars.mp4"))[i], 0.02)), `sound within 20 ms: ${beeps(made)}`);

    await place(page, [clip("camera.mov")], "mp4");
    await choose("Picture quality", "medium");
    const medium = await make_one();
    check(numbers(medium).every((n, i) => n === i) && numbers(medium).length === 300, `every frame is there, once and in order, in ${statSync(medium).size} bytes`);

    await place(page, [clip("sideways.mp4")], "mp4");
    const upright = await make_one();
    const up = stream(upright, "video");
    check(up.height > up.width && !up.side_data_list, `a sideways video comes out upright: ${up.width}×${up.height}`);

    await place(page, [clip("uneven.mp4")], "mp4");
    const uneven = await make_one();
    const [t0, t1] = [times(clip("uneven.mp4")), times(uneven)];
    check(t0.length === t1.length && t0.every((t, i) => near(t, t1[i], 0.002)), `uneven frames keep their times: ${t1.length} of ${t0.length}`);
  },

  async trimmed() {
    for (const [format, codecs] of [["mp4", "h264+aac"], ["webm", "vp9+opus"]]) {
      await place(page, [clip("minute.mp4")], format);
      await cut("0:04", "0:31");
      const made = await make_one();
      const all = numbers(made);
      check(kinds(made) === codecs, `${kinds(made)}`);
      check(near(all.length, 810, 1) && all[0] === 120 && near(all.at(-1), 929, 1), `0:04 to 0:31 is ${all.length} frames, ${all[0]} to ${all.at(-1)}`);
      // We ship no AAC encoder and don't ask the browser for its own.
      const copies = new Set(hashes(clip("minute.mp4"), "a"));
      if (format === "mp4") check(hashes(made, "a").every((h) => copies.has(h)), "every packet of AAC is one of the original’s");
      const sound = probe(made).streams.find((s) => s.codec_type === "audio");
      check(near(seconds(made), 27, 0.05) && Number(sound.duration ?? 27) <= 27.05, `${seconds(made)} s, sound ${sound.duration ?? "?"}`);
      const heard = beeps(made);
      check(heard.length === 27 && heard.every((t, i) => near(t, i, 0.025)), `beeps on the second: ${heard.slice(0, 3)}`);
      // The packets themselves, whatever a player is told to skip.
      const raw = Number(run("ffprobe", ["-v", "error", "-select_streams", "a", "-count_packets", "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0", made]).toString().replace(/\D/g, ""));
      const longest = format === "mp4" ? (27 * 48000) / 1024 : 27 / 0.02;
      check(raw <= longest + 1, `no sound from outside comes along: ${raw} packets`);
    }
  },

  async limited() {
    const under = async (limit) => {
      await place(page, [clip("minute.mp4")]);
      await page.locator(".pick .word").click();
      await page.fill("#typed", `mp4 ${limit}`);
      await page.keyboard.press("Enter");
    };
    await under("2 MB");
    const tiny = await make_one();
    check(statSync(tiny).size <= 2e6 && /^h264\+(aac|mp3)$/.test(kinds(tiny)), `2 MB leaves little for sound: ${statSync(tiny).size} bytes, ${kinds(tiny)}. ${await changes(page)}`);
    await under("100 KB");
    await main(page).click();
    await finished(page);
    check(/smallest/.test(await trouble(page)), `100 KB can’t be done: ${await trouble(page)}`);
    await under("8 MB");
    const made = await make_one();
    const { size } = statSync(made);
    check(size <= 8e6 && size >= 6.4e6, `a limit of 8 MB gives ${size} bytes`);
    check(numbers(made).length === 1800 && kinds(made) === "h264+aac", `${numbers(made).length} frames, ${kinds(made)}. ${await changes(page)}`);
  },

  async sounds() {
    for (const [name, format, codecs] of [
      ["screen.webm", "mp4", "h264+mp3"], ["studio.mov", "mp4", "h264+mp3"], ["camera.mov", "webm", "vp9+opus"], ["silent.mp4", "webm", "vp9"], ["film.mkv", "webm", "vp9"],
    ]) {
      const made = await to(name, format);
      const words = await changes(page);
      const heard = kinds(made).includes("+") ? beeps(made) : [];
      const right = heard.every((t, i) => near(t, beeps(clip(name))[i], 0.025));
      check(kinds(made).startsWith(codecs) && right, `${name} to .${format}: ${kinds(made)}, beeps ${heard.slice(0, 3)}. ${words}`);
    }
    await place(page, [clip("camera.mov")], "mp4");
    await choose("Sound", "without sound");
    const mute = await make_one();
    check(kinds(mute) === "h264" && hashes(mute, "v").join() === hashes(clip("camera.mov"), "v").join(), "without sound the picture is still carried over as it was");
    for (const name of ["screen.webm", "camcorder.ts", "camera.mov"]) {
      const made = await to(name, "mp3");
      check(kinds(made) === "mp3" && near(seconds(made), seconds(clip(name)), 0.1) && near(beeps(made)[2], 2, 0.03), `the sound of ${name} as .mp3: ${seconds(made)} s, ${beeps(made).slice(0, 3)}`);
    }
  },

  async gifs() {
    const made = await to("camera.mov", "gif");
    const { width, height, nb_frames } = stream(made, "video");
    check(width === 480 && height === 270 && near(seconds(made), 10, 0.1), `a GIF of ${width}×${height}, ${nb_frames} frames, ${seconds(made)} s, ${statSync(made).size} bytes`);
    const back = await to("moving.gif", "mp4");
    check(kinds(back) === "h264" && times(back).length === 30 && near(seconds(back), 3, 0.02), `and back: ${times(back).length} frames, ${seconds(back)} s, ${statSync(back).size} bytes of ${statSync(clip("moving.gif")).size}`);
    const off = run("ffmpeg", ["-v", "error", "-i", clip("moving.gif"), "-i", back, "-filter_complex", "[0]format=yuv420p,setpts=N/TB[a];[1]format=yuv420p,setpts=N/TB[b];[a][b]psnr=stats_file=-", "-f", "null", "-"]).toString();
    const worst = Math.min(...[...off.matchAll(/psnr_avg:([\d.]+)/g)].map((m) => Number(m[1])));
    check(worst > 25, `that look the same: ${worst} dB at worst`);
  },

  async full() {
    const film = long(clips, "large.mov", 420e6);
    const context = await chrome.newContext({ serviceWorkers: "block" });
    // Its disk runs out of space halfway.
    await context.route(/\/a\/worker-/, async (route) => {
      const res = await route.fetch();
      const small = `{ const { write } = FileSystemSyncAccessHandle.prototype;
        FileSystemSyncAccessHandle.prototype.write = function (data, o) {
          if (o.at > 2e8) throw new DOMException("full", "QuotaExceededError");
          return write.call(this, data, o);
        }; }\n`;
      await route.fulfill({ response: res, body: small + (await res.text()) });
    });
    const tight = await context.newPage();
    await tight.goto(site.url);
    await started(tight);
    const [out] = await convert(tight, [film], "mp4");
    check(/enough free space/.test(out.failed), `a full disk is named: ${out.failed}`);
    const left = await tight.evaluate(async () => {
      const names = [];
      for await (const name of (await navigator.storage.getDirectory()).keys()) names.push(name);
      return names;
    });
    check(left.length === 0, `and nothing half made is left on it ${left}`);
    await context.close();
  },

  async stopped() {
    await place(page, [clip("minute.mp4")], "webm");
    await page.waitForTimeout(1500);
    await main(page).click();
    await page.waitForTimeout(1500);
    const busy = page.workers().length;
    const start = Date.now();
    await main(page).click();
    while (page.workers().length >= busy && Date.now() - start < 3000) await page.waitForTimeout(5);
    check(Date.now() - start < 250, `Stop ends the encoder at once: ${Date.now() - start} ms with the click`);
    check(/Stopped/.test(await page.locator("#status").textContent()), "and says so");
    check(kinds(await to("silent.mp4", "mov")) === "h264", "the next video is made as usual");
  },

  async reads() {
    const axe = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");
    const told = async (what) => {
      await page.evaluate(axe);
      const bad = await page.evaluate(async () => (await axe.run(document, { resultTypes: ["violations"] })).violations.map((v) => `${v.id}: ${v.nodes[0].html.slice(0, 120)}`));
      check(bad.length === 0, `${what} has nothing for axe to fault ${bad.join(" | ")}`);
    };
    for (const [colorScheme, width] of [["light", 1440], ["dark", 1440], ["light", 390], ["dark", 390]]) {
      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await page.setViewportSize({ width, height: 900 });
      await place(page, [clip("silent.mp4")], "webm");
      await told(`${colorScheme} ${width}: a video`);
      const room = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      check(room <= 0, `and nothing scrolls sideways: ${room}`);
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.emulateMedia({ colorScheme: "light", reducedMotion: "reduce" });
    const start = page.getByRole("slider").first();
    await start.focus();
    const was = await start.getAttribute("aria-valuetext");
    await page.keyboard.press("ArrowRight");
    const now = await start.getAttribute("aria-valuetext");
    check(was !== now, `the start can be moved with a key: ${was} to ${now}`);
    const made = await make_one();
    check(times(made).length < 120, `and is: ${times(made).length} frames of 120`);
  },

  async poster() {
    await place(page, [clip("sideways.mp4")]);
    await page.waitForSelector("#stage img", { state: "attached" });
    const [w, h] = await page.locator("#stage img").first().evaluate(async (i) => (await i.decode(), [i.naturalWidth, i.naturalHeight]));
    check(h > w, `the poster shows a frame, upright: ${w}×${h}`);
    await page.screenshot({ path: join(out, "poster.png") });
  },

  async without() {
    const context = await chrome.newContext({ serviceWorkers: "block" });
    const old = await context.newPage();
    await old.addInitScript(() => delete globalThis.VideoEncoder);
    await old.goto(site.url);
    await started(old);
    await place(old, [clip("silent.mp4")]);
    await old.locator(".pick .word").click();
    const offered = (await old.locator(".case-all .types button").allTextContents()).map((t) => t.trim());
    check(!offered.some((t) => /mov|webm|mkv|gif/.test(t)) && offered.includes("mp3"), `a browser that can't write video isn't offered any: ${offered.join(" ")}`);
    await context.close();
  },

  async refused() {
    // Chrome on Linux has no decoder for HEVC, so this can only be moved.
    const [hevc] = await convert(page, [clip("iphone.mov")], "webm");
    check(hevc.failed ? /HEVC/.test(hevc.failed) && /\.mp4/.test(hevc.failed) : true, `HEVC to .webm: ${hevc.failed ?? "made"}`);
    for (const [name, bytes, words] of [
      ["old.avi", "RIFF\x10\0\0\0AVI LIST", /AVI video/], ["list.m3u8", "#EXTM3U\n#EXTINF:9,\nhttp://127.0.0.1:1/a.ts\n", /m3u8/], ["old.mpg", "\0\0\x01\xba\x44", /MPEG video/],
      ["code.ts", "export const a = 1;", /\.ts files/],
    ]) {
      await place(page, [{ name, mimeType: "", buffer: Buffer.from(bytes, "latin1") }]);
      const text = await page.locator("#notes").textContent();
      check(words.test(text), `${name}: ${text}`);
    }
    const [broken] = await convert(page, [{ name: "cut.webm", mimeType: "video/webm", buffer: Buffer.from("\x1a\x45\xdf\xa3webm....", "latin1") }], "mp4");
    check(/damaged/.test(broken.failed), `a file that stops at once: ${broken.failed}`);
  },
};

try {
  for (const [name, step] of Object.entries(steps)) {
    if (only.length && !only.includes(name)) continue;
    console.log(name);
    try {
      await step();
    } catch (e) {
      check(false, `${name}: ${String(e).slice(0, 600)}`);
    }
  }
  const outside = asked.filter((url) => !url.startsWith(site.url) && !/^(blob|data):/.test(url));
  check(outside.length === 0, `nothing was asked of anyone else: ${outside}`);
  check(said.length === 0, `nothing in the console ${said.join(" | ").slice(0, 900)}`);
} finally {
  await chrome.close();
  site.close();
}
