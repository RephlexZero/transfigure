// Keeps the app itself (never anyone's files) available offline.
// The build fills in its name and its files. Each build has its own cache,
// used only once every one of FILES is in it, so parts of two builds are
// never mixed. The engines in MORE join it when they are first used, or one
// by one while the page is idle. Those in RARE, fonts for one script each,
// join it only when they are used.
const BUILD = "dev";
const FILES = [];
const MORE = [];
const RARE = [];
const CACHE = `tf-${BUILD}`;

const path = (url) => new URL(url, location).pathname;
const sound = (url, res) =>
  res?.ok &&
  !(/\.(js|wasm|css|woff2|ttf|otf)$/.test(path(url)) && /text\/html/.test(res.headers.get("content-type")));

async function fill() {
  const cache = await caches.open(CACHE);
  await Promise.all(
    FILES.map(async (url) => {
      const res = await fetch(url, { cache: "no-cache" });
      if (!sound(url, res)) throw new Error(`${url} is not ready`);
      if (url === "/") {
        // A deploy can still be spreading: take only the page of this build.
        const html = await res.clone().text();
        const named = FILES.filter((f) => f.startsWith("/a/"));
        if (!named.every((f) => html.includes(f))) throw new Error("page is from another build");
      }
      await cache.put(url, res);
    }),
  );
}

let filling;

/** Take the engines this build doesn't have yet, from the build before it
 *  where they are the same. */
async function fill_more() {
  const cache = await caches.open(CACHE);
  for (const url of MORE) {
    if (await cache.match(url)) continue;
    const res = (await caches.match(url)) ?? (await fetch(url));
    if (!sound(url, res)) return;
    await cache.put(url, res);
  }
  for (const url of RARE) {
    const had = (await cache.match(url)) ? undefined : await caches.match(url);
    if (sound(url, had)) await cache.put(url, had);
  }
}

self.addEventListener("message", (e) => {
  if (!e.data?.fill) return;
  filling ??= fill_more().catch(() => {}).finally(() => (filling = undefined));
  e.waitUntil(filling);
});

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

async function part(request, e) {
  const hit = await kept(request.url);
  if (hit) return hit;
  let res = await fetch(request);
  if (!sound(request.url, res)) res = await fetch(request.url, { cache: "reload" });
  if (!sound(request.url, res)) return Response.error();
  if ([...MORE, ...RARE].includes(path(request.url))) {
    const copy = res.clone();
    e.waitUntil(caches.open(CACHE).then((cache) => cache.put(request.url, copy)));
  }
  return res;
}

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin) return;
  if (e.request.mode === "navigate") {
    if (url.pathname === "/" || url.pathname === "/index.html") e.respondWith(page(e.request));
  } else if (FILES.includes(url.pathname) || /\.(js|wasm|css|woff2|ttf|otf)$/.test(url.pathname)) {
    e.respondWith(part(e.request, e));
  }
});
