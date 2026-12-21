// Keeps the app itself (never anyone's files) available offline.
const CACHE = "transfigure";
// Trunk puts a content hash in these names, so a cached copy is never stale.
const FROZEN = /-[0-9a-f]{12,}[./_]|^\/fonts\//;

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));

// The page lists what it loaded; add what's missing, drop old builds.
self.addEventListener("message", (e) => {
  const keep = e.data?.keep;
  if (!Array.isArray(keep)) return;
  e.waitUntil(
    (async () => {
      const cache = await caches.open(CACHE);
      const have = new Set((await cache.keys()).map((r) => r.url));
      await Promise.all(keep.filter((u) => !have.has(u)).map((u) => cache.add(u).catch(() => {})));
      const wanted = new Set(keep);
      await Promise.all([...have].filter((u) => !wanted.has(u)).map((u) => cache.delete(u)));
    })(),
  );
});

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin) return;
  const key = url.pathname === "/" ? new URL("/", location).href : url.href;
  e.respondWith(
    (async () => {
      const cache = await caches.open(CACHE);
      if (FROZEN.test(url.pathname)) {
        const hit = await cache.match(key);
        if (hit) return hit;
      }
      try {
        const res = await fetch(e.request);
        if (res.ok && (await cache.match(key))) await cache.put(key, res.clone());
        return res;
      } catch (err) {
        const hit = await cache.match(key);
        if (hit) return hit;
        throw err;
      }
    })(),
  );
});
