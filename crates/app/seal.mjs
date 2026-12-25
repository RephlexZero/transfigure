// Runs after Trunk has built the site: tells the service worker which files
// make up this build, and lets the page run only the scripts it came with.
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const dist = process.env.TRUNK_STAGING_DIR ?? process.argv[2];
const hash = (alg, data, as) => createHash(alg).update(data).digest(as);
const edit = (name, from, to) => {
  const text = readFileSync(join(dist, name), "utf8");
  if (!text.includes(from)) throw new Error(`${name} has no ${from}`);
  writeFileSync(join(dist, name), text.replace(from, () => to));
};

const html = readFileSync(join(dist, "index.html"), "utf8");
const inline = [...html.matchAll(/<script(?![^>]*\b(?:src|ld\+json))[^>]*>([\s\S]*?)<\/script>/g)];
if (!inline.length) throw new Error("index.html has no start-up script");
const sources = inline.map(([, code]) => `'sha256-${hash("sha256", code, "base64")}'`).join(" ");
edit("_headers", "'sha256-inline'", sources);

// What the page needs to open without a connection.
const extra = /^\/(_headers|404\.html|index\.html|licences\.txt|llms\.txt|og\.png|robots\.txt|sitemap\.xml|sw\.js|worker\.js|fonts\/LICENSE.*)$/;
const files = readdirSync(dist, { recursive: true, withFileTypes: true })
  .filter((f) => f.isFile())
  .map((f) => join(f.parentPath ?? f.path, f.name).slice(dist.length).replaceAll("\\", "/"))
  .map((f) => (f.startsWith("/") ? f : `/${f}`))
  .filter((f) => !extra.test(f))
  .sort();
const build = hash("sha256", [html, ...files.map((f) => f + hash("sha256", readFileSync(join(dist, f)), "hex"))].join("\n"), "hex").slice(0, 16);
edit("sw.js", 'const BUILD = "dev";', `const BUILD = "${build}";`);
edit("sw.js", "const FILES = [];", `const FILES = ${JSON.stringify(["/", ...files])};`);
