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

const is_page = (url) => !path(url).split("/").pop().includes(".");

/** A deploy can still be spreading: a page is only kept if it names the files
 *  of this build. One without the converter names only its style. */
async function ours(url, res) {
  if (!is_page(url)) return true;
  const html = await res.clone().text();
  const converts = html.includes('id="manifest"');
  return FILES.filter((f) => f.startsWith("/a/") && (converts || f.endsWith(".css"))).every((f) => html.includes(f));
}

async function fill() {
  const cache = await caches.open(CACHE);
  await Promise.all(
    FILES.map(async (url) => {
      const res = await fetch(url, { cache: "no-cache" });
      if (!sound(url, res)) throw new Error(`${url} is not ready`);
      if (!(await ours(url, res))) throw new Error("page is from another build");
      await cache.put(url, res);
    }),
  );
}

let filling;
let paused = false;

/** Take the engines this build doesn't have yet, from the build before it
 *  where they are the same. */
async function fill_more() {
  const cache = await caches.open(CACHE);
  for (const url of MORE) {
    if (paused) return;
    if (await cache.match(url)) continue;
    const page = is_page(url);
    const res = (!page && (await caches.match(url))) || (await fetch(url, page ? { cache: "no-cache" } : {}));
    if (!sound(url, res) || !(await ours(url, res))) return;
    await cache.put(url, res);
  }
  for (const url of RARE) {
    const had = (await cache.match(url)) ? undefined : await caches.match(url);
    if (sound(url, had)) await cache.put(url, had);
  }
}

self.addEventListener("message", (e) => {
  if (typeof e.data?.fill !== "boolean") return;
  // While someone has files open, the engines wait: the page lists what is
  // fetched, and it should be only what those files needed.
  paused = !e.data.fill;
  if (paused) return;
  filling ??= fill_more()
    .then(async () => {
      for (const tab of await self.clients.matchAll()) tab.postMessage({ kept: true });
    })
    .catch(() => {})
    .finally(() => (filling = undefined));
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
  const at = path(request.url);
  const saved = (await caches.open(CACHE)).match(at === "/index.html" ? "/" : at);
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
    if (["/", "/index.html", ...MORE].includes(url.pathname)) e.respondWith(page(e.request));
  } else if (FILES.includes(url.pathname) || /\.(js|wasm|css|woff2|ttf|otf)$/.test(url.pathname)) {
    e.respondWith(part(e.request, e));
  }
});
