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
