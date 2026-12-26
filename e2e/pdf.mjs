import { inflateSync } from "node:zlib";

/** A small PDF whose pages say `a1`, `a2` and so on, the first of them with a
 *  picture-sized box so that pages can be told apart. */
export function pdf(letter, count, size = [300, 400]) {
  const objects = [];
  const kids = Array.from({ length: count }, (_, i) => `${4 + i * 2} 0 R`).join(" ");
  objects.push("<< /Type /Catalog /Pages 2 0 R >>");
  objects.push(`<< /Type /Pages /Kids [${kids}] /Count ${count} /MediaBox [0 0 ${size.join(" ")}] /Resources << /Font << /F1 3 0 R >> >> >>`);
  objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
  for (let i = 1; i <= count; i++) {
    const words = `BT /F1 90 Tf 40 150 Td (${letter}${i}) Tj ET 0 0 1 RG 6 w 20 20 ${i * 20} 40 re S`;
    objects.push(`<< /Type /Page /Parent 2 0 R /Contents ${4 + i * 2 - 1} 0 R >>`);
    objects.push(`<< /Length ${words.length} >>\nstream\n${words}\nendstream`);
  }
  let out = "%PDF-1.4\n";
  const at = [];
  objects.forEach((o, i) => {
    at.push(out.length);
    out += `${i + 1} 0 obj\n${o}\nendobj\n`;
  });
  const list = out.length;
  out += `xref\n0 ${at.length + 1}\n0000000000 65535 f \n${at.map((n) => `${String(n).padStart(10, "0")} 00000 n \n`).join("")}`;
  out += `trailer\n<< /Size ${at.length + 1} /Root 1 0 R >>\nstartxref\n${list}\n%%EOF\n`;
  return { name: `${letter}.pdf`, mimeType: "application/pdf", buffer: Buffer.from(out, "latin1") };
}

/** What a PDF says page by page, as [words, turn], read by following its page
 *  tree, so that nothing of ours vouches for it. */
export function read(bytes) {
  const text = bytes.toString("latin1");
  const objects = new Map();
  for (const m of text.matchAll(/(\d+) 0 obj\s*/g)) {
    const from = m.index + m[0].length;
    const body = text.slice(from, text.indexOf("endobj", from));
    const at = body.search(/stream\r?\n/);
    if (at < 0) {
      objects.set(Number(m[1]), body);
      continue;
    }
    const head = body.slice(0, at);
    const start = from + at + body.slice(at).match(/^stream\r?\n/)[0].length;
    const raw = bytes.subarray(start, start + Number(head.match(/\/Length (\d+)/)[1]));
    const data = /FlateDecode/.test(head) ? inflateSync(raw).toString("latin1") : raw.toString("latin1");
    objects.set(Number(m[1]), head + data);
    if (!/\/Type\s*\/ObjStm/.test(head)) continue;
    const first = Number(head.match(/\/First (\d+)/)[1]);
    const list = data.slice(0, first).trim().split(/\s+/).map(Number);
    for (let i = 0; i < list.length; i += 2) objects.set(list[i], data.slice(first + list[i + 1], first + (list[i + 3] ?? data.length)));
  }
  const pages = [];
  const walk = (id) => {
    const node = objects.get(id);
    const kids = node.match(/\/Kids\s*\[(.*?)\]/s);
    if (kids) return [...kids[1].matchAll(/(\d+) 0 R/g)].forEach((k) => walk(Number(k[1])));
    const streams = [...node.match(/\/Contents\s*(\[.*?\]|\d+ 0 R)/s)[1].matchAll(/(\d+) 0 R/g)];
    const said = streams.map((s) => objects.get(Number(s[1]))).join(" ");
    pages.push([(said.match(/\(([^)]*)\)\s*Tj/) ?? [])[1], Number(node.match(/\/Rotate (\d+)/)?.[1] ?? 0)]);
  };
  const catalog = [...objects.values()].find((o) => /\/Type\s*\/Catalog/.test(o));
  walk(Number(catalog.match(/\/Pages (\d+)/)[1]));
  return pages;
}
