// Keeps the app itself (never anyone's files) available offline.
// seal.mjs fills in the build and its files. Each build has its own cache,
// complete or not used at all, so parts of two builds are never mixed.
const BUILD = "dev";
const FILES = [];
const CACHE = `tf-${BUILD}`;

const path = (url) => new URL(url, location).pathname;
const sound = (url, res) =>
  res?.ok &&
  !(/\.(js|wasm|css|woff2)$/.test(path(url)) && /text\/html/.test(res.headers.get("content-type")));

async function fill() {
  const cache = await caches.open(CACHE);
  await Promise.all(
    FILES.map(async (url) => {
      const res = await fetch(url, { cache: "no-cache" });
      if (!sound(url, res)) throw new Error(`${url} is not ready`);
      if (url === "/") {
        // A deploy can still be spreading: take only the page of this build.
        const html = await res.clone().text();
        const named = FILES.filter((f) => /-[0-9a-f]{12,}(_bg)?\.\w+$/.test(f));
        if (!named.every((f) => html.includes(f))) throw new Error("page is from another build");
      }
      await cache.put(url, res);
    }),
  );
}

async function tidy() {
  // The build before this one stays for tabs still running it.
  const older = (await caches.keys()).filter((name) => name !== CACHE);
  await Promise.all(older.slice(0, -1).map((name) => caches.delete(name)));
  // 0.2 kept scripts from here for ever, although their names never change.
  const old = await caches.open("transfigure");
  for (const r of await old.keys()) if (path(r.url).startsWith("/snippets/")) await old.delete(r);
  if (!(await old.keys()).length) await caches.delete("transfigure");
}

self.addEventListener("install", (e) => e.waitUntil(fill().then(() => self.skipWaiting())));
self.addEventListener("activate", (e) => e.waitUntil(tidy().then(() => self.clients.claim())));

const kept = async (url) => {
  const hit = (await (await caches.open(CACHE)).match(url)) ?? (await caches.match(url));
  return sound(url, hit) ? hit : undefined;
};

// The page comes from the network while there is one, so a new build shows at
// once; its cached copy is only ever the one that matches the cached files.
async function page(request) {
  const saved = (await caches.open(CACHE)).match("/");
  const slow = new Promise((ok) => setTimeout(ok, 5000)).then(() => saved);
  const fresh = fetch(request).then((res) => (res.ok ? res : saved.then((s) => s ?? res)));
  try {
    return (await Promise.race([fresh, slow])) ?? (await fresh);
  } catch (err) {
    const hit = await saved;
    if (hit) return hit;
    throw err;
  }
}

async function part(request) {
  const hit = await kept(request.url);
  if (hit) return hit;
  let res = await fetch(request);
  if (!sound(request.url, res)) res = await fetch(request.url, { cache: "reload" });
  return sound(request.url, res) ? res : Response.error();
}

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin) return;
  if (e.request.mode === "navigate") {
    if (url.pathname === "/" || url.pathname === "/index.html") e.respondWith(page(e.request));
  } else if (FILES.includes(url.pathname) || /\.(js|wasm|css|woff2)$/.test(url.pathname)) {
    e.respondWith(part(e.request));
  }
});
