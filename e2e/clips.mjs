// Makes the videos that the video checks and the checks on real devices use,
// with ffmpeg. Usage: node e2e/clips.mjs <folder>
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

/** The colours of nearly every video, said in the file as cameras do. */
const PLAIN = "setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv,format=yuv420p[v]";
const HDR = "setparams=color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc:range=tv,format=yuv420p10le[v]";

/** Twelve squares along the top count the frames in binary, so that a test can
 *  read which frame it is looking at. */
const counted = (size, rate, seconds, colours = PLAIN) => {
  const side = Math.round(size[0] / 24);
  const bit = (b) => `drawbox=x=${b * side}:y=0:w=${side}:h=${side}:t=fill:color=`;
  const squares = Array.from({ length: 12 }, (_, b) => `${bit(b)}black,${bit(b)}white:enable='mod(floor(n/${2 ** b}),2)'`);
  return `testsrc2=s=${size.join("x")}:r=${rate}:d=${seconds},${squares.join()},${colours}`;
};
/** A tenth of a second of sound at the start of every second. */
const beeps = (seconds, rate = 48000) =>
  `aevalsrc='0.5*lt(mod(t,1),0.1)*sin(2*PI*1000*t)|0.5*lt(mod(t,1),0.1)*sin(2*PI*1500*t)':s=${rate}:d=${seconds}[a]`;

const HD = [1920, 1080];
const X264 = "-c:v libx264 -preset veryfast -profile:v high";
const X265 = "-c:v libx265 -preset ultrafast -tag:v hvc1 -x265-params log-level=error";
const AAC = "-c:a aac -b:a 128k";
const both = "-map [v] -map [a]";
const PLACE = "-metadata title=Harbour -metadata location=+51.38-002.36/ -movflags use_metadata_tags";

/** Each is a filter, or a clip it is made from, and what to do with it. */
const CLIPS = {
  "camera.mov": [`${counted(HD, 30, 10)};${beeps(10)}`, `${both} ${X264} -b:v 8M ${AAC} ${PLACE}`],
  "minute.mp4": [`${counted(HD, 30, 60)};${beeps(60)}`, `${both} ${X264} -b:v 5M ${AAC}`],
  "iphone.mov": [`${counted(HD, 30, 6)};${beeps(6)}`, `${both} ${X265} -b:v 6M ${AAC}`, 90],
  "iphone hdr.mov": [
    `${counted(HD, 30, 6, HDR)};${beeps(6)}`,
    `${both} ${X265} -b:v 6M ${AAC}`,
  ],
  "sideways.mp4": ["camera.mov", "-t 4 -c copy", 90],
  "screen.webm": [`${counted([1280, 720], 30, 8)};${beeps(8)}`, `${both} -c:v libvpx-vp9 -deadline realtime -cpu-used 8 -b:v 2M -c:a libopus`],
  "film.mkv": [`${counted([1280, 720], 24, 8)};${beeps(8)}`, `${both} ${X264} -b:v 3M -c:a ac3 -b:a 192k`],
  "camcorder.ts": [`${counted([1280, 720], 25, 6)};${beeps(6)}`, `${both} ${X264} -b:v 3M ${AAC}`],
  "studio.mov": [`${counted([1280, 720], 30, 4)};${beeps(4)}`, `${both} ${X264} -b:v 4M -c:a pcm_s16le`],
  "uneven.mp4": [
    `testsrc2=s=1280x720:r=30:d=6,select='not(mod(n,2))+lt(n,60)',${PLAIN};${beeps(6)}`,
    `${both} -fps_mode vfr ${X264} -b:v 3M ${AAC}`,
  ],
  "silent.mp4": [counted([1280, 720], 30, 4), `-map [v] ${X264} -b:v 3M`],
  "bars.mp4": [`smptehdbars=s=1920x1080:r=30:d=3,${PLAIN};${beeps(3)}`, `${both} ${X264} -b:v 4M ${AAC}`],
  "moving.gif": [`testsrc2=s=480x270:r=10:d=3[v]`, "-map [v]"],
};

export function make(folder, names = Object.keys(CLIPS)) {
  mkdirSync(folder, { recursive: true });
  const run = (args) => execFileSync("ffmpeg", ["-hide_banner", "-loglevel", "error", "-y", ...args], { stdio: ["ignore", "inherit", "inherit"] });
  for (const name of names) {
    const out = join(folder, name);
    if (existsSync(out)) continue;
    const [from, how, turn] = CLIPS[name];
    const half = join(folder, `half-${name}`);
    const input = CLIPS[from] ? (make(folder, [from]), ["-i", join(folder, from)]) : ["-filter_complex", from];
    run([...input, ...how.split(" "), half]);
    if (turn) {
      run(["-display_rotation", String(turn), "-i", half, "-c", "copy", join(folder, `turned-${name}`)]);
      renameSync(join(folder, `turned-${name}`), half);
    }
    renameSync(half, out);
  }
}

/** Copies of a clip one after another until they are so many bytes. */
export function long(folder, name, bytes) {
  const out = join(folder, name);
  if (existsSync(out)) return out;
  make(folder, ["minute.mp4"]);
  const one = join(folder, "minute.mp4");
  const times = Math.ceil(bytes / 38e6);
  const list = join(folder, "list.txt");
  writeFileSync(list, `file '${one}'\n`.repeat(times));
  execFileSync("ffmpeg", ["-hide_banner", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0", "-i", list, "-c", "copy", "-f", "mov", out]);
  return out;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) make(process.argv[2] ?? "target/clips");
