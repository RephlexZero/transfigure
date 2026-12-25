// Sound that only the browser can decode in full: surround AAC, and the upper
// half of HE-AAC. It travels on as a WAV file with the original inside, whose
// tags the engine copies.

const MOST_BYTES = 40e6;
const MOST_DECODED = 1e9;
const RATES = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000];
/** Which speakers each number of channels means, in the order of WAV files. */
const SPEAKERS = { 1: 0x4, 2: 0x3, 3: 0x7, 4: 0x33, 5: 0x37, 6: 0x3f, 8: 0x63f };

export const can_listen = () => typeof OfflineAudioContext === "function";

function find(bytes, word) {
  const [a, b, c, d] = [...word].map((l) => l.charCodeAt(0));
  for (let i = bytes.indexOf(a); i >= 0; i = bytes.indexOf(a, i + 1)) {
    if (bytes[i + 1] === b && bytes[i + 2] === c && bytes[i + 3] === d) return i;
  }
  return -1;
}

/** The sampling rate a file names, and its length in seconds if it does. */
function about(bytes) {
  if (bytes[0] === 0xff && (bytes[1] & 0xf6) === 0xf0) return { rate: RATES[(bytes[2] >> 2) & 15] };
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
  const sound = find(bytes, "mp4a");
  const times = find(bytes, "mvhd");
  const long = bytes[times + 4] === 1;
  const scale = times + (long ? 24 : 16);
  if (sound < 0 || times < 0 || Math.max(sound, scale) + 40 > bytes.length) return {};
  return {
    rate: view.getUint16(sound + 28),
    seconds: (long ? Number(view.getBigUint64(scale + 4)) : view.getUint32(scale + 4)) / view.getUint32(scale),
  };
}

function wav(sound, file) {
  const channels = sound.numberOfChannels;
  const size = sound.length * channels * 4;
  const head = new DataView(new ArrayBuffer(12 + 48 + 8));
  const say = (at, word) => [...word].forEach((l, i) => head.setUint8(at + i, l.charCodeAt(0)));
  const odd = file.size % 2;
  say(0, "RIFF");
  head.setUint32(4, 4 + 48 + 8 + file.size + odd + 8 + size, true);
  say(8, "WAVEfmt ");
  head.setUint32(16, 40, true);
  head.setUint16(20, 0xfffe, true);
  head.setUint16(22, channels, true);
  head.setUint32(24, sound.sampleRate, true);
  head.setUint32(28, sound.sampleRate * channels * 4, true);
  head.setUint16(32, channels * 4, true);
  head.setUint16(34, 32, true);
  head.setUint16(36, 22, true);
  head.setUint16(38, 32, true);
  head.setUint32(40, SPEAKERS[channels] ?? 0, true);
  // The kind of sample: floating point.
  [3, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71].forEach((b, i) => head.setUint8(44 + i, b));
  say(60, "orig");
  head.setUint32(64, file.size, true);
  const lead = new DataView(new ArrayBuffer(8));
  [...("data")].forEach((l, i) => lead.setUint8(i, l.charCodeAt(0)));
  lead.setUint32(4, size, true);

  const parts = [head, file, new Uint8Array(odd), lead];
  const each = Array.from({ length: channels }, (_, c) => sound.getChannelData(c));
  const BLOCK = 2 ** 18;
  for (let from = 0; from < sound.length; from += BLOCK) {
    const frames = Math.min(BLOCK, sound.length - from);
    const mixed = new Float32Array(frames * channels);
    each.forEach((own, c) => {
      for (let i = 0; i < frames; i++) mixed[i * channels + c] = own[from + i];
    });
    // Blobs may live on disk, so the samples needn't all stay in memory.
    parts.push(new Blob([mixed]));
  }
  return new Blob(parts);
}

/** The whole sound of a file, or nothing when this browser can't. */
export async function heard(file) {
  if (!can_listen() || file.size > MOST_BYTES) return;
  try {
    const bytes = await file.arrayBuffer();
    let { rate, seconds } = about(new Uint8Array(bytes));
    if (!rate) return;
    // HE-AAC may only name the rate of its lower half.
    if (rate <= 24000) rate *= 2;
    if ((seconds ?? 0) * rate * 6 * 4 > MOST_DECODED) return;
    const sound = await new OfflineAudioContext(1, 1, rate).decodeAudioData(bytes);
    return sound.length ? wav(sound, file) : undefined;
  } catch {
    // Not a kind of sound this browser knows.
  }
}
