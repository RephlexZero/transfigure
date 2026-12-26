// A stand-in for Cloudflare Pages: applies _headers, answers ETags, and serves
// 404.html for a missing file (or, without one, index.html with status 200).
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { existsSync, readFileSync, statSync } from "node:fs";
import { extname, join, normalize } from "node:path";
import { pathToFileURL } from "node:url";

const TYPES = {
  ".html": "text/html; charset=utf-8", ".js": "application/javascript", ".css": "text/css; charset=utf-8",
  ".wasm": "application/wasm", ".svg": "image/svg+xml", ".png": "image/png", ".ico": "image/x-icon", ".woff2": "font/woff2",
  ".webmanifest": "application/manifest+json", ".txt": "text/plain; charset=utf-8", ".xml": "application/xml",
};

function rules(root) {
  const out = [];
  if (!existsSync(join(root, "_headers"))) return out;
  for (const line of readFileSync(join(root, "_headers"), "utf8").split("\n")) {
    if (/^\S/.test(line)) out.push({ at: line.trim(), set: [], unset: [] });
    else if (line.trim().startsWith("! ")) out.at(-1).unset.push(line.trim().slice(2));
    else if (line.includes(":")) {
      const i = line.indexOf(":");
      out.at(-1).set.push([line.slice(0, i).trim(), line.slice(i + 1).trim()]);
    }
  }
  return out.map(({ at, set, unset }) => ({
    test: new RegExp(`^${at.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/:[a-z]+/g, "[^.]+").replaceAll("*", ".*")}$`),
    set,
    unset,
  }));
}

/** Serve `site.root`, which a test may swap for another build at any time. */
export async function serve(root, port = 0) {
  const site = { root, asked: [], broken: new Set() };
  const server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    site.asked.push({ method: req.method, path });
    if (site.broken.has(path)) return req.socket.destroy();
    let status = 200;
    let file = join(site.root, normalize(path));
    if (existsSync(file) && statSync(file).isDirectory()) file = join(file, "index.html");
    if (!existsSync(file) && existsSync(`${file}.html`)) file += ".html";
    if (!existsSync(file)) {
      const lost = join(site.root, "404.html");
      if (existsSync(lost)) [file, status] = [lost, 404];
      else file = join(site.root, "index.html");
    }
    const body = readFileSync(file);
    const etag = `"${createHash("sha1").update(body).digest("hex")}"`;
    res.setHeader("content-type", TYPES[extname(file)] ?? "application/octet-stream");
    res.setHeader("cache-control", "public, max-age=0, must-revalidate");
    res.setHeader("etag", etag);
    const said = new Set();
    for (const { test, set, unset } of rules(site.root)) {
      if (!test.test(path) && !test.test(`https://${req.headers.host}${path}`)) continue;
      for (const k of unset) res.removeHeader(k);
      for (const [k, v] of set) {
        const before = said.has(k) && res.getHeader(k);
        res.setHeader(k, before ? `${before}, ${v}` : v);
        said.add(k);
      }
    }
    // Pages does this to every missing file, whatever _headers says.
    if (status === 404) res.setHeader("cache-control", "no-store");
    if (status === 200 && req.headers["if-none-match"] === etag) return res.writeHead(304).end();
    res.writeHead(status).end(req.method === "HEAD" ? undefined : body);
  });
  await new Promise((ok) => server.listen(port, "127.0.0.1", ok));
  site.url = `http://localhost:${server.address().port}/`;
  site.close = () => {
    server.closeAllConnections();
    server.close();
  };
  return site;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  console.log((await serve(process.argv[2] ?? "dist", Number(process.argv[3] ?? 8080))).url);
}
