// Videos. The browser's own codecs do the heavy work, Mediabunny reads and
// writes the containers, and our WASM keeps the colours right, writes GIFs and
// makes MP3 where a video's old sound doesn't fit its new file. We ship no AAC
// encoder and never ask the browser for its own: AAC is only ever copied.
import {
  AudioSampleSink, BlobSource, BufferTarget, Conversion, CustomAudioEncoder, EncodedPacket, Input,
  MATROSKA, MP4, MPEG_TS, MkvOutputFormat, MovOutputFormat, Mp4OutputFormat, Output, QTFF, Quality, StreamTarget,
  VideoSample, VideoSampleSink, VideoSampleSource, WEBM, WavOutputFormat, WebMOutputFormat,
  getFirstEncodableVideoCodec, registerEncoder,
} from "mediabunny";
import init, { Gif, Moving, Mp3, scale_rgb, scale_yuv } from "glue";
import { disk, fresh, sweep } from "./disk.js";

// Not HLS: a playlist would have the reader fetch what it names.
const READS = [MP4, QTFF, MATROSKA, WEBM, MPEG_TS];

const MOVIES = { video: ["avc", "hevc"], writes: ["avc"], sound: ["aac", "mp3", "ac3", "eac3"], speaks: "mp3" };
/** What each container takes as it is, and what is made for it otherwise. */
const KINDS = {
  mp4: { ...MOVIES, format: (o) => new Mp4OutputFormat(o) },
  mov: { ...MOVIES, sound: [...MOVIES.sound, "pcm"], format: (o) => new MovOutputFormat(o) },
  mkv: { ...MOVIES, video: ["avc", "hevc", "vp8", "vp9", "av1"], sound: [...MOVIES.sound, "opus", "vorbis", "flac", "pcm"], format: () => new MkvOutputFormat() },
  webm: { video: ["vp8", "vp9", "av1"], writes: ["vp9", "vp8"], sound: ["opus", "vorbis"], speaks: "opus", format: () => new WebMOutputFormat() },
};
/** Whether a container takes such a sound as it is. */
const holds = (kind, codec) => !!codec && kind.sound.includes(codec.replace(/^pcm-.*/, "pcm"));
const CODECS = { avc: "H.264", hevc: "HEVC", vp8: "VP8", vp9: "VP9", av1: "AV1", prores: "ProRes" };
const BT709 = { primaries: "bt709", transfer: "bt709", matrix: "bt709", fullRange: false };
/** Results larger than this are written to disk while they are made. */
const IN_MEMORY = 50e6;
const GIF_WIDTH = 480;
const GIF_RATE = 12;

const fault = (fault, more) => JSON.stringify({ fault, ...more });
const other = (message) => fault("Other", { message });
const note = (code, ...what) => ({ code, count: Math.max(1, what.length), what });
const even = (n) => Math.max(2, Math.round(n / 2) * 2);

/** MP3 for a video, from our own encoder. */
class Speaker extends CustomAudioEncoder {
  static supports(codec, { numberOfChannels, sampleRate }) {
    return codec === "mp3" && numberOfChannels <= 2 && [32000, 44100, 48000].includes(sampleRate);
  }
  init() {
    const { numberOfChannels, sampleRate, bitrate } = this.config;
    this.mp3 = new Mp3(numberOfChannels, sampleRate, Math.round((bitrate ?? 160000) / 1000));
    this.said = false;
  }
  encode(sample) {
    // What the encoder and a player hold back, so that sound meets picture.
    this.at ??= Math.round(sample.timestamp * sample.sampleRate) - 1057;
    const pcm = new Float32Array(sample.allocationSize({ format: "f32", planeIndex: 0 }) / 4);
    sample.copyTo(pcm, { format: "f32", planeIndex: 0 });
    this.mp3.push(pcm);
    this.#emit();
  }
  flush() {
    this.mp3.finish();
    this.#emit();
  }
  close() {
    this.mp3.free();
  }
  #emit() {
    const { numberOfChannels, sampleRate } = this.config;
    for (let frame; (frame = this.mp3.frame()); this.at += 1152) {
      const meta = this.said ? undefined : { decoderConfig: { codec: "mp3", numberOfChannels, sampleRate } };
      this.said = true;
      this.onPacket(new EncodedPacket(frame, "key", this.at / sampleRate, 1152 / sampleRate), meta);
    }
  }
}

/** The library falls back on whatever encoder there is when it finds that it
 *  can't copy a sound. This keeps the browser's AAC out of that. */
function no_aac() {
  const ask = globalThis.AudioEncoder?.isConfigSupported;
  if (!ask) return;
  AudioEncoder.isConfigSupported = async (config) =>
    /^mp4a\.(40|67)/.test(config.codec) ? { supported: false, config } : ask.call(AudioEncoder, config);
}

export default async function start(module) {
  no_aac();
  registerEncoder(Speaker);
  sweep().catch(() => {});
  return init(module);
}

/** Engines are handed fonts; this one needs none. */
export const provide = () => {};

// ── Files on disk ───────────────────────────────────

/** Somewhere to write: memory, or for a large result a file of the browser's
 *  own that no other site can see. `done` gives what was written. */
async function place(bytes) {
  const memory = () => {
    const target = new BufferTarget();
    return { target, onDisk: false, done: async (type) => new Blob([target.buffer], { type }) };
  };
  let access;
  try {
    // Held until this worker ends. By then the page holds it too.
    const handle = bytes > IN_MEMORY && (await fresh());
    if (!handle) return memory();
    access = await handle.createSyncAccessHandle();
    // What was written of it may be all the space there was.
    const spoilt = async () => {
      access.close();
      await (await disk()).removeEntry(handle.name).catch(() => {});
    };
    const target = new StreamTarget(
      new WritableStream({
        // A stream that fails to write is not told to abort as well.
        write: async ({ data, position }) => {
          try {
            access.write(data, { at: position });
          } catch (e) {
            await spoilt();
            throw e;
          }
        },
        close: () => (access.flush(), access.close()),
        abort: spoilt,
      }),
      { chunked: true, chunkSize: 4 << 20 },
    );
    return { target, onDisk: true, done: () => handle.getFile() };
  } catch {
    access?.close();
    return memory();
  }
}

// ── Frames ──────────────────────────────────────────

let pen;
/** A frame drawn by the browser, for those whose bytes can't be had. */
function drawn(sample, width, height) {
  if (pen?.canvas.width !== width || pen.canvas.height !== height) {
    pen = new OffscreenCanvas(width, height).getContext("2d", { willReadFrequently: true });
  }
  pen.fillStyle = "#fff";
  pen.fillRect(0, 0, width, height);
  sample.draw(pen, 0, 0, width, height);
  return pen.getImageData(0, 0, width, height).data;
}

/** Every frame that is encoded comes through here, resized or not: Chrome's
 *  canvas gives full-range colours, and Firefox labels its own wrongly. */
function shaped(width, height) {
  return async (sample) => {
    const { format, visibleRect, timestamp, duration } = sample;
    const [w, h] = [visibleRect.width, visibleRect.height];
    let bytes;
    let colorSpace = BT709;
    if (format === "I420" || format === "NV12") {
      if (w === width && h === height) return sample;
      const from = new Uint8Array(sample.allocationSize());
      await sample.copyTo(from);
      bytes = scale_yuv(from, format === "NV12", w, h, width, height);
      colorSpace = sample.colorSpace;
    } else if (/^(RGB|BGR)[AX]$/.test(format)) {
      const from = new Uint8Array(sample.allocationSize());
      await sample.copyTo(from);
      bytes = scale_rgb(from, format[0] === "B", w, h, width, height);
    } else {
      bytes = scale_rgb(new Uint8Array(drawn(sample, width, height).buffer), false, width, height, width, height);
    }
    return new VideoSample(bytes, { format: "I420", codedWidth: width, codedHeight: height, timestamp, duration, colorSpace });
  };
}

// ── What is in a file ───────────────────────────────

async function opened(file) {
  const input = new Input({ source: new BlobSource(file), formats: READS });
  if (!(await input.canRead())) throw fault("Damaged");
  const picture = await input.getPrimaryVideoTrack();
  const sound = await input.getPrimaryAudioTrack();
  if (!picture && !sound) throw fault("Damaged");
  return { input, picture, sound, seconds: await input.computeDuration() };
}

/** Its picture, or a reason why there is none to be had. */
async function seen({ picture }, must_decode = true) {
  if (!picture) throw other("There is no picture in this file, only sound.");
  if (must_decode && !(await picture.canDecode())) {
    const codec = await picture.getCodec();
    const name = CODECS[codec] ? `, which is ${CODECS[codec]}` : "";
    const way = codec === "hevc" ? " Safari can. Here it can still become a .mov, .mp4 or .mkv, at its full size and quality." : "";
    throw other(`This browser can’t read the picture in this video${name}.${way}`);
  }
  return picture;
}

const sides = async (picture) => [await picture.getDisplayWidth(), await picture.getDisplayHeight()];

/** “720p” is about the shorter side, so that upright videos work too. */
function fitted([w, h], side) {
  const k = side ? Math.min(1, side / Math.min(w, h)) : 1;
  return [even(w * k), even(h * k)];
}

/** What a quality from 1 to 100 takes, in bits for each pixel shown. */
const grade = (quality) => 0.02 + 0.12 * (quality / 100) ** 2;

/** The bitrate for a picture: enough for its size, and no more than the
 *  original had for as many pixels. */
async function bitrate(picture, [w, h], quality) {
  const { averagePacketRate, averageBitrate } = await picture.computePacketStats(200);
  const pixels = w * h * Math.min(60, averagePacketRate || 30);
  const [w0, h0] = await sides(picture);
  const denser = (await picture.getCodec()) === "avc" ? 1 : 1.6;
  const had = averageBitrate * denser * ((w * h) / (w0 * h0)) ** 0.75;
  // Small pictures need more for each pixel.
  const wanted = grade(quality) * pixels * (921600 / (w * h)) ** 0.15;
  return Math.round(Math.max(60000, Math.min(wanted, had * (0.25 + 0.65 * (quality / 100) ** 2))));
}

/** Titles and the like, but never the place, unless everything was asked for. */
function described(details, notes) {
  return ({ raw, ...plain }) => {
    if (details === "all") return { raw, ...plain };
    const place = Object.keys(raw ?? {}).some((key) => /location|xyz|gps/i.test(key));
    if (place) notes.push(note("PlaceRemoved", "the place"));
    return details === "none" ? {} : plain;
  };
}

// ── Making videos ───────────────────────────────────

const MIMES = { mp4: "video/mp4", mov: "video/quicktime", mkv: "video/x-matroska", webm: "video/webm" };

/** What happens to the sound: copied, made anew, or lost. */
async function voiced(sound, kind, kbps) {
  const codec = await sound.getCodec();
  if (holds(kind, codec) && !kbps) return { copies: true, options: {} };
  if (!(await sound.canDecode())) return { lost: true, options: { discard: true } };
  const channels = await sound.getNumberOfChannels();
  const rate = await sound.getSampleRate();
  const sampleRate = kind.speaks === "opus" ? 48000 : [32000, 44100, 48000].includes(rate) ? rate : rate % 11025 ? 48000 : 44100;
  return {
    mixed: channels > 2,
    name: kind.speaks === "opus" ? "Opus" : "MP3",
    options: {
      codec: kind.speaks,
      numberOfChannels: Math.min(2, channels),
      sampleRate,
      quality: new Quality({ bitrate: (kbps || (channels > 1 ? 160 : 96)) * 1000 }),
      forceTranscode: true,
    },
  };
}

/** One attempt. `rate` is the picture's bitrate, or nothing to copy it. */
async function written(film, kind, plan) {
  const { input } = film;
  const { rate, size, codec, voice, clip, tags, soft, bytes, step } = plan;
  const to = await place(bytes);
  const output = new Output({ format: kind.format({ fastStart: to.onDisk ? false : "in-memory" }), target: to.target });
  const video = rate
    ? {
        codec,
        process: shaped(...size),
        processedWidth: size[0],
        processedHeight: size[1],
        quality: new Quality({ bitrate: rate }),
        hardwareAcceleration: soft ? "prefer-software" : "no-preference",
        forceTranscode: true,
      }
    : {};
  const job = await Conversion.init({
    input,
    output,
    tracks: "primary",
    video,
    audio: voice?.options ?? { discard: true },
    trim: clip ? { start: clip[0], end: clip[1] } : undefined,
    // Never a piece of sound from outside what was asked for.
    copy: { boundaryPolicy: clip ? "shrink" : "expand", shiftTolerance: clip ? 0 : 0.1 },
    tags,
    showWarnings: false,
  });
  const lost = job.discardedTracks.filter((d) => d.reason !== "discarded_by_user" && !/max_track/.test(d.reason));
  if (!job.isValid || lost.some((d) => d.track.type === "video")) {
    throw other("This browser can’t write the picture of this video in that format.");
  }
  const silent = lost.some((d) => d.track.type === "audio");
  if (silent && voice?.copies) {
    // It looked as if it could be copied. Making it anew is the next best.
    await output.cancel();
    return written(film, kind, { ...plan, voice: await voiced(film.sound, kind, 160) });
  }
  job.onProgress = (share) => step(share, 1);
  await job.execute();
  return { file: await to.done(MIMES[plan.to]), voice, silent };
}

const FLAKY = /EncodingError|OperationError|InvalidStateError|NotSupportedError/;
/** Graphics drivers fail in ways that nobody can ask about beforehand. The
 *  browser's own software then finishes the job. */
async function twice(once) {
  try {
    return await once(false);
  } catch (e) {
    if (!FLAKY.test(e?.name)) throw e;
  }
  try {
    return await once(true);
  } catch (e) {
    throw FLAKY.test(e?.name) ? other("This browser stopped partway through this video. It may be damaged.") : e;
  }
}

async function made(file, to, { options, own }, step) {
  const kind = KINDS[to];
  const film = await opened(file);
  const { clip, mute } = own;
  const [from, until] = clip ?? [0, film.seconds];
  const seconds = Math.min(until, film.seconds) - from;
  const limit = options.max_bytes ?? 0;
  const picture = await seen(film, false);
  const whole = await sides(picture);
  let size = fitted(whole, options.max_edge);
  const smaller = size[0] < whole[0] - 1;
  const fits = kind.video.includes(await picture.getCodec());
  const copies = fits && !smaller && !clip && !options.quality && !(limit && file.size > limit);
  if (!copies) await seen(film);

  const notes = [];
  const tags = described(options.details, notes);
  const kbps = limit && !copies ? Math.min(160, Math.max(32, Math.round((limit * 8 * 0.15) / seconds / 8000) * 8)) : 0;
  let voice;
  if (film.sound && !mute) {
    voice = await voiced(film.sound, kind, 0);
    // With a limit the old sound may only stay while it is small.
    if (kbps && voice.copies && ((await film.sound.computePacketStats()).averageBitrate ?? 0) > kbps * 1200) {
      voice = await voiced(film.sound, kind, kbps);
    }
  }
  const spoken = !voice || voice.lost ? 0 : voice.copies ? (await film.sound.computePacketStats()).averageBitrate : (kbps || 160) * 1000;

  let rate = 0;
  let codec;
  if (!copies) {
    rate = await bitrate(picture, size, options.quality ?? 85);
    if (limit) {
      const room = ((limit * 8) / seconds - spoken) * 0.95;
      if (room < 40000) throw fault("OverLimit", { least: Math.ceil(((60000 + spoken) * seconds) / 8) });
      const { averagePacketRate } = await picture.computePacketStats(200);
      const bits = ([w, h]) => room / (w * h * (averagePacketRate || 30));
      // A small sharp picture beats a large smeared one.
      for (const side of [1080, 720, 480, 360, 240]) if (bits(size) < 0.03) size = fitted(whole, Math.min(side, options.max_edge || side));
      if (size[0] < whole[0] - 1 && !smaller) notes.push(note("Shrunk", `${size[0]} by ${size[1]}`));
      rate = Math.round(Math.min(rate, room));
    }
    codec = await getFirstEncodableVideoCodec(kind.writes, { width: size[0], height: size[1], quality: new Quality({ bitrate: rate }) });
    if (!codec) throw other(`This browser can’t make a .${to} of this size. Try a smaller one, or another format.`);
  }

  const bytes = copies ? file.size : ((rate + spoken) * seconds) / 8;
  const attempt = (rate) => twice((soft) => written(film, kind, { to, rate, size, codec, voice, clip, tags, soft, bytes, step }));
  let done = await attempt(rate);
  if (limit && !copies) {
    // One correction, now that it is known what this picture takes.
    const over = done.file.size > limit;
    const sound = (spoken * seconds) / 8;
    const next = Math.round((rate * (limit * 0.94 - sound)) / Math.max(1, done.file.size - sound));
    const room = done.file.size < limit * 0.8 && rate < (await bitrate(picture, size, options.quality ?? 85)) * 0.95;
    if (next > 0 && (over || room)) {
      const again = await attempt(over ? next : Math.min(next, await bitrate(picture, size, options.quality ?? 85)));
      if (again.file.size <= limit || again.file.size < done.file.size) done = again;
    }
    if (done.file.size > limit) throw fault("OverLimit", { least: done.file.size });
  }

  voice = done.voice;
  const silent = voice?.lost || done.silent;
  if (silent) notes.push(note("SoundLost"));
  if (voice?.mixed && !silent) notes.push(note("Downmixed"));
  if (voice?.name && !silent) notes.push(note("SoundRemade", voice.name));
  if (!copies && (await picture.hasHighDynamicRange().catch(() => false))) notes.push(note("ToneMapped", "video"));
  const rest = await film.input.getTracks();
  const left = rest.filter((t) => ![picture, film.sound].includes(t));
  const names = { video: "another picture", audio: "another sound track", subtitle: "subtitles" };
  if (left.length) notes.push({ code: "ObjectsDropped", count: left.length, what: [...new Set(left.map((t) => names[t.type]))] });
  const untouched = copies && (!voice || !!voice.copies);
  if (untouched) notes.push(note("CopiedExactly"));
  // The name of a place is found out once for every attempt.
  const once = notes.filter((n, i) => notes.findIndex((m) => m.code === n.code) === i);
  return { file: done.file, report: { notes: once, size, seconds, untouched } };
}

// ── Moving pictures ─────────────────────────────────

async function gif(file, { options, own }, step) {
  const film = await opened(file);
  const picture = await seen(film);
  const [w0, h0] = await sides(picture);
  const width = Math.min(options.max_edge || GIF_WIDTH, w0);
  const height = Math.max(1, Math.round((h0 * width) / w0));
  const [from, until] = own.clip ?? [0, film.seconds];
  const count = Math.max(1, Math.floor((Math.min(until, film.seconds) - from) * GIF_RATE));
  const times = Array.from({ length: count }, (_, i) => from + i / GIF_RATE);
  const some = times.filter((_, i) => i % Math.ceil(count / 12) === 0);
  const bytes = await twice(async (soft) => {
    const sink = new VideoSampleSink(picture, { hardwareAcceleration: soft ? "prefer-software" : "no-preference" });
    const out = new Gif(width, height);
    try {
      const pixels = (sample) => {
        const data = drawn(sample, width, height);
        sample.close();
        return data;
      };
      for await (const sample of sink.samplesAtTimestamps(some)) if (sample) out.sample(pixels(sample));
      let [i, shown, last] = [0, 0];
      for await (const sample of sink.samplesAtTimestamps(times)) {
        if (sample) last = pixels(sample);
        const due = Math.round((++i * 100) / GIF_RATE);
        if (last) {
          out.add(last, due - shown);
          shown = due;
        }
        step(i, count);
      }
      return out.finish();
    } finally {
      out.free();
    }
  });
  return { file: new Blob([bytes], { type: "image/gif" }), report: { notes: [], size: [width, height], seconds: count / GIF_RATE } };
}

/** A GIF that moves becomes a video a tenth of its size. */
async function from_gif(file, to, { options }, step) {
  const kind = KINDS[to];
  const bytes = new Uint8Array(await file.arrayBuffer());
  const open = () => {
    try {
      return new Moving(bytes);
    } catch {
      throw fault("Damaged");
    }
  };
  const count = open();
  const whole = [count.width, count.height];
  const size = fitted(whole, options.max_edge);
  const frame = new Uint8Array(whole[0] * whole[1] * 4);
  let [frames, ticks] = [0, 0];
  for (let stays; (stays = count.draw(frame)) !== undefined; ticks += stays) frames++;
  const cleared = count.clear;
  count.free();
  if (!frames) throw fault("Damaged");
  const rate = (frames * 100) / ticks;
  const quality = new Quality({ bitrate: Math.round(Math.max(150000, size[0] * size[1] * rate * grade(options.quality ?? 85))) });
  const codec = await getFirstEncodableVideoCodec(kind.writes, { width: size[0], height: size[1], quality });
  if (!codec) throw other(`This browser can’t make a .${to} of this size.`);
  return twice(async (soft) => {
    const target = new BufferTarget();
    const output = new Output({ format: kind.format({ fastStart: "in-memory" }), target });
    const source = new VideoSampleSource({ codec, quality, hardwareAcceleration: soft ? "prefer-software" : "no-preference" });
    output.addVideoTrack(source);
    await output.start();
    const reader = open();
    let at = 0;
    for (let i = 0; i < frames; i++) {
      const stays = reader.draw(frame);
      const sample = new VideoSample(scale_rgb(frame, false, ...whole, ...size), {
        format: "I420", codedWidth: size[0], codedHeight: size[1], timestamp: at / 100, duration: stays / 100, colorSpace: BT709,
      });
      await source.add(sample);
      sample.close();
      at += stays;
      step(i + 1, frames);
    }
    reader.free();
    await output.finalize();
    const notes = cleared ? [note("AlphaFlattened")] : [];
    return { file: new Blob([target.buffer], { type: MIMES[to] }), report: { notes, size, seconds: at / 100 } };
  });
}

/** One frame, for the poster. */
async function still(file, { options, own }) {
  const film = await opened(file);
  const picture = await seen(film);
  const [w, h] = await sides(picture);
  const k = Math.min(1, (options.max_edge ?? Infinity) / Math.max(w, h));
  const canvas = new OffscreenCanvas(Math.max(1, Math.round(w * k)), Math.max(1, Math.round(h * k)));
  const sample = await twice(async (soft) => {
    const sink = new VideoSampleSink(picture, { hardwareAcceleration: soft ? "prefer-software" : "no-preference" });
    // Many videos start in the dark.
    return (await sink.getSample(own.clip?.[0] ?? Math.min(1, film.seconds / 10))) ?? sink.getSample(await picture.getFirstTimestamp());
  });
  if (!sample) throw fault("Damaged");
  sample.draw(canvas.getContext("2d"), 0, 0, canvas.width, canvas.height);
  sample.close();
  return { file: await canvas.convertToBlob({ type: "image/jpeg", quality: 0.85 }), report: { notes: [], size: [w, h], seconds: film.seconds } };
}

/** Its sound as samples, for the engine that writes sound. */
async function samples(file, step) {
  const film = await opened(file);
  if (!film.sound) throw other("This video has no sound.");
  if (!(await film.sound.canDecode())) throw other("This browser can’t read the sound in this video.");
  const channels = await film.sound.getNumberOfChannels();
  const rate = await film.sound.getSampleRate();
  const bytes = film.seconds * rate * channels * 4;
  const to = await place(bytes);
  const output = new Output({ format: new WavOutputFormat({ large: bytes > 4e9 }), target: to.target });
  const job = await Conversion.init({
    input: film.input,
    output,
    tracks: "primary",
    video: { discard: true },
    audio: { codec: "pcm-f32" },
    showWarnings: false,
  });
  if (!job.isValid) throw other("This browser can’t read the sound in this video.");
  job.onProgress = (share) => step(share, 1);
  await job.execute();
  return { file: await to.done("audio/wav"), report: { notes: [], seconds: film.seconds } };
}

async function about(file) {
  const film = await opened(file);
  const size = film.picture ? await sides(film.picture) : null;
  return { report: { notes: [], size, seconds: film.seconds } };
}

function made_from(from, to, file, job, step) {
  if (to === "about") return about(file);
  if (to === "jpg") return still(file, job);
  if (to === "pcm") return samples(file, step);
  if (from === "gif") return from_gif(file, to, job, step);
  if (to === "gif") return gif(file, job, step);
  return made(file, to, job, step);
}

/** One file through this engine: `{ file, about, report }`. A fault is
 *  thrown as JSON text, like those of the other engines. */
export async function film(input, about, { from, to }, { options, own = {} }, step) {
  const file = input instanceof Blob ? input : new Blob([input]);
  const name = to === "pcm" ? about.name : `${about.name.replace(/\.[^./]{1,5}$/, "")}.${to}`;
  try {
    return { about: { name, id: to }, ...(await made_from(from, to, file, { options, own }, step)) };
  } catch (e) {
    if (typeof e === "string") throw e;
    if (e?.name === "QuotaExceededError") throw other("There isn’t enough free space on this device for the new video.");
    console.warn(e);
    throw e instanceof WebAssembly.RuntimeError ? e : fault("Damaged");
  }
}
