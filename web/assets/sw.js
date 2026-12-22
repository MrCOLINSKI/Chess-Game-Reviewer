// Offline support: the app, the engine and the data files it has used are kept in the
// browser, so Hindsight opens and runs without a connection (reviews of saved PGNs, puzzles,
// openings, games against Stockfish). Fetching games from chess.com/Lichess still needs one.
//
// - The page (/) comes from the network when it answers within a few seconds, else from the
//   cache (and the network copy still replaces it once it arrives).
// - A page is only kept once its build's files (web-*, style-*) are kept too, so the cached
//   page can always start.
// - Content-hashed files, the engine and the versioned data files never change under a URL:
//   served from the cache once there.
// - Icons and brand images can change under their URL: the network first, the cache offline.
// - Old builds' files are dropped once a newer page has been kept.
const CACHE = "hindsight";
const FIXED = /^\/(web-|style-|stockfish\/|puzzles\/|openings\.txt|master_book\.bin)/;
const FRESH = /^\/(icons|brand)\//;
const SLOW_MS = 4000;

self.addEventListener("install", (e) => {
  self.skipWaiting();
  // The page just loaded and its build: its files usually come straight from the HTTP cache.
  e.waitUntil(
    (async () => {
      const res = await fetch("/");
      if (res.ok) await keepPage(await caches.open(CACHE), await res.text());
    })().catch(() => {}),
  );
});

self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));

self.addEventListener("fetch", (e) => {
  const req = e.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== location.origin || url.pathname.startsWith("/api/")) return;
  // The app has one page (routes live in the #hash); a file opened directly (/version.txt,
  // /stockfish/COPYING.txt) is that file, not the app.
  const isPage = url.pathname === "/" || url.pathname === "/index.html" || !/\.\w+$/.test(url.pathname);
  if (isPage && (req.mode === "navigate" || url.pathname === "/" || url.pathname === "/index.html")) {
    page(e);
  } else if (FIXED.test(url.pathname)) {
    e.respondWith(fixed(e, url));
  } else if (FRESH.test(url.pathname)) {
    e.respondWith(fresh(e));
  }
});

// The app files a page loads: its content-hashed script, WebAssembly and stylesheet.
function buildFiles(html) {
  const names = html.match(/(web|style)-[0-9a-f]{8,}[\w.-]*\.(js|wasm|css)/g) || [];
  return [...new Set(names)].map((n) => "/" + n);
}

// A real file (a missing one comes back as the app's page, which must never be kept).
function usable(res) {
  const type = res.headers.get("Content-Type") || "";
  return res.status === 200 && !type.startsWith("text/html");
}

// Fetches a file that never changes under its URL. A page in its place (a deploy still
// spreading) may be sitting in the browser's own cache: asked for once more past it.
async function get(req) {
  const res = await fetch(req);
  const html = (res.headers.get("Content-Type") || "").startsWith("text/html");
  return html ? fetch(req, { cache: "reload" }) : res;
}

// The site's cache, or null when the browser won't give one (storage blocked or broken):
// everything then comes from the network, as without this worker.
const open = () => caches.open(CACHE).catch(() => null);

// Downloads in progress, by path: the page's own request for a file waits for this one
// instead of downloading it a second time.
const pending = new Map();

function keep(cache, path) {
  let p = pending.get(path);
  if (!p) {
    p = (async () => {
      try {
        const res = await get(path);
        if (!usable(res)) throw new Error(`${path}: ${res.status}`);
        await cache.put(path, res);
      } finally {
        pending.delete(path);
      }
    })();
    pending.set(path, p);
  }
  return p;
}

// Keeps a page as "/" once every file of its build is kept, then drops other builds' files.
async function keepPage(cache, html) {
  const files = buildFiles(html);
  if (!files.length) return;
  const have = await Promise.all(files.map((f) => cache.match(f)));
  await Promise.all(files.filter((_, i) => !have[i]).map((f) => keep(cache, f)));
  await cache.put("/", new Response(html, { headers: { "Content-Type": "text/html; charset=utf-8" } }));
  await prune(cache, html);
}

// The page: network first (a new build shows straight away); the cached copy offline, or when
// the network is slow to answer.
function page(e) {
  const req = e.request.mode === "navigate" ? "/" : e.request;
  let saving = Promise.resolve();
  const net = fetch(req).then((res) => {
    if (res.ok) {
      const copy = res.clone();
      saving = copy.text().then(async (html) => keepPage(await caches.open(CACHE), html));
    }
    return res;
  });
  e.waitUntil(net.then(() => saving).catch(() => {}));
  e.respondWith(
    (async () => {
      const slow = new Promise((r) => setTimeout(r, SLOW_MS, "slow"));
      const first = await Promise.race([net.catch(() => "offline"), slow]);
      if (first instanceof Response && first.status < 500) return first;
      const hit = await caches.match("/").catch(() => null);
      if (hit) return hit;
      return first instanceof Response ? first : net;
    })(),
  );
}

// A file that never changes under its URL: the cached copy, else fetch and keep it.
async function fixed(e, url) {
  const req = e.request;
  const cache = await open();
  if (!cache) return fetch(req);
  let hit = await cache.match(req);
  if (hit) return hit;
  // Already on its way into the cache (a new build's files): wait for that copy.
  const wait = !url.search && pending.get(url.pathname);
  if (wait) {
    try {
      await wait;
      hit = await cache.match(req);
      if (hit) return hit;
    } catch {}
  }
  const res = await get(req);
  if (usable(res)) {
    const copy = res.clone();
    const kept = (async () => {
      // An older version of a data file (other ?v=) is replaced.
      if (url.search) {
        for (const k of await cache.keys()) {
          const u = new URL(k.url);
          if (u.pathname === url.pathname && u.search !== url.search) await cache.delete(k);
        }
      }
      await cache.put(req, copy);
    })().catch(() => {});
    e.waitUntil(kept);
  }
  return res;
}

// Icons and brand images: the network (usually the HTTP cache) first, the kept copy offline.
async function fresh(e) {
  const req = e.request;
  const cache = await open();
  if (!cache) return fetch(req);
  try {
    const res = await fetch(req);
    if (usable(res)) e.waitUntil(cache.put(req, res.clone()).catch(() => {}));
    return res;
  } catch (err) {
    const hit = await cache.match(req);
    if (hit) return hit;
    throw err;
  }
}

// Drops the app files of builds other than the one `html` loads.
async function prune(cache, html) {
  const live = new Set(buildFiles(html));
  for (const k of await cache.keys()) {
    const path = new URL(k.url).pathname;
    if (/^\/(web|style)-/.test(path) && !live.has(path)) await cache.delete(k);
  }
}
