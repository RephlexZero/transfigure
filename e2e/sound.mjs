// Sound that only the browser can read in full. Usage: npm run e2e:sound -- [site]
import { readFileSync } from "node:fs";
import { browser, check, convert, listen, started } from "./lib.mjs";
import { serve } from "./serve.mjs";

const site = await serve(process.argv[2] ?? "dist");
const chrome = await browser();
const file = (name, buffer) => ({ name, mimeType: "audio/mp4", buffer });
const surround = file("surround.m4a", readFileSync("crates/converter/tests/fixtures/audio/surround.m4a"));

async function visit(before = () => {}) {
  const context = await chrome.newContext({ serviceWorkers: "block" });
  const page = await context.newPage();
  const said = listen(page);
  await before(page);
  await page.goto(site.url);
  await started(page);
  return { page, context, said };
}

/** What a WAV file holds: its kind, and each channel's samples. */
function read_wav(bytes) {
  let at = 12;
  const found = {};
  while (at + 8 <= bytes.length) {
    const size = bytes.readUInt32LE(at + 4);
    found[bytes.toString("latin1", at, at + 4)] = bytes.subarray(at + 8, at + 8 + size);
    at += 8 + size + (size % 2);
  }
  const channels = found["fmt "].readUInt16LE(2);
  const width = found["fmt "].readUInt16LE(14) / 8;
  const frames = found.data.length / channels / width;
  const sample = (i, c) => found.data.readIntLE((i * channels + c) * width, width) / 2 ** (width * 8 - 1);
  return { channels, rate: found["fmt "].readUInt32LE(4), frames, sample, bits: width * 8 };
}

/** How loud one note is in one channel. */
function tone({ rate, frames, sample }, c, hertz) {
  let [re, im] = [0, 0];
  const from = Math.floor(frames / 4);
  const count = Math.floor(frames / 2);
  for (let i = 0; i < count; i++) {
    const turn = (2 * Math.PI * hertz * i) / rate;
    re += sample(from + i, c) * Math.cos(turn);
    im += sample(from + i, c) * Math.sin(turn);
  }
  return (2 * Math.hypot(re, im)) / count;
}

try {
  {
    const { page, context, said } = await visit();
    const [out] = await convert(page, [surround], "wav");
    const wav = read_wav(out.bytes);
    check(wav.channels === 6 && wav.bits === 16, `surround AAC keeps its channels: ${wav.channels}, ${wav.bits} bits`);
    const own = [0, 1, 2, 4, 5].map((c) => [0, 1, 2, 4, 5].map((o) => tone(wav, c, 300 + 200 * o)));
    const apart = own.every((row, c) => row.every((level, o) => (c === o ? level > 0.05 : level < 0.02)));
    check(apart, `each speaker has its own sound: ${own.map((r) => r.map((v) => v.toFixed(2)).join(" ")).join(" | ")}`);
    const [mp3] = await convert(page, [surround], "mp3");
    check(mp3.bytes?.length > 1000, "surround AAC makes an MP3");
    check(said.length === 0, `no console errors ${said.join(" | ")}`);
    await context.close();
  }

  {
    const { page, context } = await visit((page) => page.addInitScript(() => delete globalThis.OfflineAudioContext));
    const [out] = await convert(page, [surround], "wav");
    const why = await page.locator(".problem").first().textContent();
    check(out.failed && /surround sound in AAC/.test(why), `says so where the browser can't: ${why}`);
    await context.close();
  }

  if (process.env.HE_AAC) {
    const he = file("he.m4a", readFileSync(process.env.HE_AAC));
    const { page, context } = await visit();
    const [out] = await convert(page, [he], "wav");
    const wav = read_wav(out.bytes);
    check(wav.rate >= 32000, `HE-AAC is read in full: ${wav.rate} Hz`);
    await page.locator(".row-file").last().click();
    const notes = await page.locator(".notes").allTextContents();
    check(!notes.join().includes("HE-AAC"), "with nothing to say about missing pitches");
    await context.close();
  }
} finally {
  await chrome.close();
  site.close();
}
