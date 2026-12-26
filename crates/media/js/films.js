// The page's side of videos: what this browser can write, and an end to files
// on its disk that nothing shows any more.
import { hold, ours, sweep } from "./disk.js";

/** Long enough for a browser to finish saving a file that was then removed. */
const LINGER = 60_000;
const SIZE = { width: 1280, height: 720, bitrate: 2e6, framerate: 30 };

async function writes(...codecs) {
  for (const codec of codecs) {
    const answer = await globalThis.VideoEncoder?.isConfigSupported({ codec, ...SIZE }).catch(() => {});
    if (answer?.supported) return true;
  }
  return false;
}

/** The names of the engines that work here. Without H.264 there is little
 *  use in any of it. */
async function able() {
  if (!globalThis.VideoDecoder || !(await writes("avc1.42001f", "avc1.640028"))) return [];
  return (await writes("vp09.00.31.08", "vp8")) ? ["media", "webm"] : ["media"];
}

const holding = new Map();

globalThis.films = {
  able,
  /** Keeps a result that is on disk. Gives its name, for `letGo`. */
  keep(file) {
    if (!ours(file.name)) return undefined;
    holding.set(file.name, hold(file.name));
    return file.name;
  },
  letGo(name) {
    setTimeout(async () => {
      (await holding.get(name))?.();
      holding.delete(name);
      // The worker that wrote it may still be there, holding it too.
      const folder = await navigator.storage.getDirectory();
      await folder.removeEntry(name).catch(() => {});
    }, LINGER);
  },
  sweep: () => void setTimeout(sweep, 1000),
};
sweep();
