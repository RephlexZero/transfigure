// What an engine reads its files from and writes its results to. Files are
// read a slice at a time, and results are kept in pieces, so neither has to
// fit in the engine's own memory.

export const joined = (parts) => {
  if (parts.length === 1) return parts[0];
  const all = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    all.set(p, at);
    at += p.length;
  }
  return all;
};

export class Port {
  #inputs;
  #ended;
  #step;
  #now = null;

  /** `inputs` are Blobs in a worker, bytes anywhere. `ended(name, parts)`
   *  gets each result as soon as the next one starts, or at `end`. */
  constructor(inputs, ended, step) {
    this.#inputs = inputs;
    this.#ended = ended;
    this.#step = step;
  }

  size(i) {
    return this.#inputs[i].size ?? this.#inputs[i].length;
  }

  read(i, at, into) {
    const input = this.#inputs[i];
    const until = Math.min(at + into.length, this.size(i));
    if (until <= at) return 0;
    into.set(
      input instanceof Blob
        ? new Uint8Array(new FileReaderSync().readAsArrayBuffer(input.slice(at, until)))
        : input.subarray(at, until),
    );
    return until - at;
  }

  begin(name) {
    this.end();
    this.#now = { name, head: [], body: null };
  }

  write(chunk) {
    // The chunk is a window onto the engine's memory, which moves.
    (this.#now.body ?? this.#now.head).push(chunk.slice());
  }

  body() {
    this.#now.head = [joined(this.#now.head)];
    this.#now.body = [];
  }

  patch(at, bytes) {
    if (!this.#now.body) this.#now.head = [joined(this.#now.head)];
    this.#now.head[0].set(bytes, at);
  }

  step(done, total) {
    this.#step(done, total);
  }

  end() {
    const now = this.#now;
    this.#now = null;
    if (now) this.#ended(now.name, [...now.head, ...(now.body ?? [])]);
  }
}

/** Pixels as they travel between engines; see `formats/src/raw.rs`. */
export function raw(width, height, pixels, approximate) {
  const head = new DataView(new ArrayBuffer(48));
  [0x54, 0x46, 0x52, 0x41, 0x57, 0, 0, 1].forEach((b, i) => head.setUint8(i, b));
  head.setUint32(8, width, true);
  head.setUint32(12, height, true);
  head.setUint8(16, 8);
  head.setUint8(18, approximate ? 1 : 0);
  head.setUint32(36, 1, true);
  return [new Uint8Array(head.buffer), new Uint8Array(pixels.buffer)];
}

let honest;

/** Whether pixels come back from a canvas as they were drawn. Some browsers
 *  change them so that sites can't tell people apart. */
export function canvas_is_honest(canvas) {
  if (honest !== undefined) return honest;
  const side = 16;
  Object.assign(canvas, { width: side, height: side });
  const pen = canvas.getContext("2d", { willReadFrequently: true });
  const colour = (i) => [(i * 37) % 256, (i * 91) % 256, (i * 151) % 256];
  for (let i = 0; i < side * side; i++) {
    pen.fillStyle = `rgb(${colour(i)})`;
    pen.fillRect(i % side, Math.floor(i / side), 1, 1);
  }
  const { data } = pen.getImageData(0, 0, side, side);
  honest = data.every((v, at) => v === (at % 4 === 3 ? 255 : colour(at >> 2)[at % 4]));
  return honest;
}
