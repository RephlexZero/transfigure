// Prints pictures: splits one into blue and red halftones, makes small copies,
// scores how alike two are, and finds where a format would cut one up. A
// worker of its own, so the converter's workers stay free for converting.
const WAVE = Float32Array.from({ length: 1024 }, (_, i) => Math.cos((i / 1024) * 2 * Math.PI) / 4 + 0.25);

function pixels(bitmap, w, h, ground) {
  const pen = new OffscreenCanvas(w, h).getContext("2d", { willReadFrequently: true });
  if (ground) {
    pen.fillStyle = ground;
    pen.fillRect(0, 0, w, h);
  }
  pen.drawImage(bitmap, 0, 0, w, h);
  return pen.getImageData(0, 0, w, h).data;
}

function luma(px) {
  const y = new Float32Array(px.length / 4);
  for (let i = 0, j = 0; j < y.length; i += 4, j++) y[j] = px[i] * 0.299 + px[i + 1] * 0.587 + px[i + 2] * 0.114;
  return y;
}

/** On paper an ink darkens, so each plate prints where its complement is
 *  missing. On a dark screen it adds light instead. */
function plates(bitmap, { w, h, lite, inks }) {
  const px = pixels(bitmap, w, h, lite ? "#fff" : null);
  const cell = Math.max(5, w / 128);
  const hard = cell * 0.62;
  return [15, 75].map((angle, red) => {
    const ink = parseInt(inks[red].slice(1), 16);
    const [r, g, b] = [ink >> 16, (ink >> 8) & 255, ink & 255];
    const made = new ImageData(w, h);
    const out = made.data;
    const s = (Math.sin((angle * Math.PI) / 180) / cell) * 1024;
    const k = (Math.cos((angle * Math.PI) / 180) / cell) * 1024;
    for (let y = 0, i = 0; y < h; y++) {
      for (let x = 0; x < w; x++, i += 4) {
        const pr = px[i] / 255;
        const pg = px[i + 1] / 255;
        const pb = px[i + 2] / 255;
        let a;
        if (lite) {
          a = red ? (1 - pg * 0.55 - pb * 0.45) * 1.12 - (1 - pr) * 0.16 : (1 - pr) * 1.06;
          a = a * a * (3 - 2 * a) * 0.55 + a * 0.45;
        } else a = red ? pr * 1.05 : pg * 0.4 + pb * 0.75 - pr * 0.1;
        a = (a * 1.12 - 0.04 - WAVE[(x * k + y * s) & 1023] - WAVE[(y * k - x * s) & 1023]) * hard + 0.5;
        out[i] = r;
        out[i + 1] = g;
        out[i + 2] = b;
        out[i + 3] = a <= 0 ? 0 : a >= 1 ? 255 : a * 255;
      }
    }
    const canvas = new OffscreenCanvas(w, h);
    canvas.getContext("2d").putImageData(made, 0, 0);
    return canvas.transferToImageBitmap();
  });
}

/** Structural similarity on 8 by 8 blocks, averaged with its own worst tenth
 *  so that one ruined area counts. */
function likeness(a, b, w, h) {
  const all = [];
  for (let y = 0; y + 8 <= h; y += 8) {
    for (let x = 0; x + 8 <= w; x += 8) {
      let [ma, mb, aa, bb, ab] = [0, 0, 0, 0, 0];
      for (let j = 0; j < 8; j++) {
        for (let i = 0; i < 8; i++) {
          const p = a[(y + j) * w + x + i];
          const q = b[(y + j) * w + x + i];
          ma += p;
          mb += q;
          aa += p * p;
          bb += q * q;
          ab += p * q;
        }
      }
      ma /= 64;
      mb /= 64;
      const apart = aa / 64 - ma * ma + bb / 64 - mb * mb;
      all.push(((2 * ma * mb + 6.5) * (2 * (ab / 64 - ma * mb) + 58.5)) / ((ma * ma + mb * mb + 6.5) * (apart + 58.5)));
    }
  }
  if (!all.length) return null;
  all.sort((p, q) => p - q);
  const mean = (l) => l.reduce((n, v) => n + v, 0) / l.length;
  return (mean(all) + mean(all.slice(0, Math.ceil(all.length / 10)))) / 2;
}

/** Where a block codec would cut: split while a block is still busy. */
function cuts(bitmap, { w, h, big, small, busy }) {
  const y = luma(pixels(bitmap, w, h, "#fff"));
  const out = [];
  const split = (x0, y0, size) => {
    let [n, sum, squares] = [0, 0, 0];
    const step = Math.max(1, size >> 4);
    for (let j = y0; j < Math.min(h, y0 + size); j += step) {
      for (let i = x0; i < Math.min(w, x0 + size); i += step) {
        const v = y[j * w + i];
        n++;
        sum += v;
        squares += v * v;
      }
    }
    if (size > small && squares / n - (sum / n) ** 2 > busy) {
      const half = size / 2;
      for (const [i, j] of [[0, 0], [half, 0], [0, half], [half, half]]) {
        if (x0 + i < w && y0 + j < h) split(x0 + i, y0 + j, half);
      }
    } else out.push([x0, y0, Math.min(size, w - x0), Math.min(size, h - y0)]);
  };
  for (let j = 0; j < h; j += big) for (let i = 0; i < w; i += big) split(i, j, big);
  return out;
}

/** The size of a picture, and a copy of it no longer than `edge`. */
async function copy(bitmap, { edge, type }) {
  const { width: w, height: h } = bitmap;
  const k = Math.min(1, edge / Math.max(w, h));
  if (!edge || k === 1) return { w, h };
  const canvas = new OffscreenCanvas(Math.max(1, Math.round(w * k)), Math.max(1, Math.round(h * k)));
  const pen = canvas.getContext("2d");
  pen.imageSmoothingQuality = "high";
  pen.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  return { w, h, blob: await canvas.convertToBlob({ type, quality: 0.82 }) };
}

async function like(bitmap, { other }) {
  const made = await createImageBitmap(other);
  const w = Math.min(900, bitmap.width);
  const h = Math.round((w * bitmap.height) / bitmap.width);
  const [a, b] = [bitmap, made].map((p) => luma(pixels(p, w, h, "#fff")));
  made.close();
  return likeness(a, b, w, h);
}

const JOBS = { plates, cuts, copy, like };

new PerformanceObserver((list) => {
  postMessage({ fetched: list.getEntries().map((e) => [e.name, performance.timeOrigin + e.startTime, e.decodedBodySize]) });
}).observe({ type: "resource", buffered: true });

onmessage = async ({ data: m }) => {
  let bitmap;
  try {
    bitmap = await createImageBitmap(m.blob);
    const out = await JOBS[m.job](bitmap, m);
    postMessage({ id: m.id, out }, m.job === "plates" ? out : []);
  } catch (e) {
    postMessage({ id: m.id, error: String(e) });
  }
  bitmap?.close();
};
