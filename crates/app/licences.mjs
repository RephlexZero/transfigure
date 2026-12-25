// Runs after Trunk has built the site: writes down whose work is inside it
// and on what terms, from the packages this build was made of.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const dist = process.env.TRUNK_STAGING_DIR ?? process.argv[2];
const meta = JSON.parse(
  execFileSync(
    "cargo",
    ["metadata", "--format-version", "1", "--filter-platform", "wasm32-unknown-unknown"],
    { maxBuffer: 1 << 28 },
  ),
);
const packages = new Map(meta.packages.map((p) => [p.id, p]));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const app = meta.packages.find((p) => p.name === "transfigure-app").id;
const runsAtBuild = (p) => p.targets.some((t) => t.kind.includes("proc-macro"));

const used = new Set();
const queue = [app];
while (queue.length) {
  const id = queue.pop();
  if (used.has(id) || runsAtBuild(packages.get(id))) continue;
  used.add(id);
  for (const dep of nodes.get(id).deps) {
    if (dep.dep_kinds.some((k) => k.kind === null)) queue.push(dep.pkg);
  }
}

const texts = new Map();
const lines = [];
for (const id of used) {
  const p = packages.get(id);
  if (meta.workspace_members.includes(id)) continue;
  const folder = dirname(p.manifest_path);
  const name = `${p.name} ${p.version}`;
  lines.push(
    `${name}: ${p.license ?? "see its licence file"}. ${p.repository ?? `https://crates.io/crates/${p.name}`}`,
  );
  const files = readdirSync(folder).filter((f) => /^(licen[cs]e|copying|notice|copyright)/i.test(f));
  for (const file of files) {
    const path = join(folder, file);
    let text;
    try {
      text = readFileSync(path, "utf8").replace(/\r/g, "").trim();
    } catch {
      continue;
    }
    texts.set(text, [...(texts.get(text) ?? []), name]);
  }
}
for (const file of readdirSync(join(dist, "fonts")).filter((f) => f.startsWith("LICENSE"))) {
  texts.set(readFileSync(join(dist, "fonts", file), "utf8").trim(), [file.slice(8, -4)]);
}
if (existsSync("LICENSE")) texts.delete(readFileSync("LICENSE", "utf8").replace(/\r/g, "").trim());

const rule = `\n\n${"=".repeat(72)}\n\n`;
const intro = `Transfigure is free software under the AGPL-3.0-only licence.
Its source, and its changes to anyone else's, are at
https://github.com/RephlexZero/transfigure

It is built with the work of these projects:

${lines.sort().join("\n")}`;
const parts = [...texts].map(([text, names]) => `${names.sort().join(", ")}\n\n${text}`).sort();
writeFileSync(join(dist, "licences.txt"), [intro, ...parts].join(rule) + "\n");
