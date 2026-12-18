// Offline support: the app, the engine and the data files it has used are kept in the
// browser, so Hindsight opens and runs without a connection (reviews of saved PGNs, puzzles,
// openings, games against Stockfish). Fetching games from chess.com/Lichess still needs one.
//
// - The page (/) comes from the network when it can, else from the cache.
// - Content-hashed files (web-*, style-*), the engine and the versioned data files never
//   change under a URL: served from the cache once there.
// - Old builds' files are dropped once a newer page has been fetched.
const CACHE = "hindsight";
const FIXED = /^\/(web-|style-|stockfish\/|puzzles\/|openings\.txt|master_book\.bin|icons\/|brand\/)/;

self.addEventListener("install", (e) => {
  self.skipWaiting();
  e.waitUntil(caches.open(CACHE).then((c) => c.add("/")).catch(() => {}));
});

self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));

self.addEventListener("fetch", (e) => {
  const req = e.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== location.origin || url.pathname.startsWith("/api/")) return;
  if (req.mode === "navigate" || url.pathname === "/" || url.pathname === "/index.html") {
    e.respondWith(page(e));
  } else if (FIXED.test(url.pathname)) {
    e.respondWith(fixed(req, url));
  }
});

// The page: network first (a new build shows straight away), the cached copy offline.
async function page(e) {
  const cache = await caches.open(CACHE);
  try {
    const res = await fetch(e.request.mode === "navigate" ? "/" : e.request);
    if (res.ok) {
      const copy = res.clone();
      e.waitUntil(copy.text().then(async (html) => {
        await cache.put("/", new Response(html, { headers: { "Content-Type": "text/html; charset=utf-8" } }));
        await prune(cache, html);
      }));
    }
    return res;
  } catch (err) {
    const hit = await cache.match("/");
    if (hit) return hit;
    throw err;
  }
}

// A file that never changes under its URL: the cached copy, else fetch and keep it.
async function fixed(req, url) {
  const cache = await caches.open(CACHE);
  const hit = await cache.match(req);
  if (hit) return hit;
  const res = await fetch(req);
  // A missing file comes back as the app's page: never keep that in its place.
  const type = res.headers.get("Content-Type") || "";
  if (res.status === 200 && !type.startsWith("text/html")) {
    const copy = res.clone();
    (async () => {
      // An older version of a data file (other ?v=) is replaced.
      if (url.search) {
        for (const k of await cache.keys()) {
          const u = new URL(k.url);
          if (u.pathname === url.pathname && u.search !== url.search) await cache.delete(k);
        }
      }
      await cache.put(req, copy);
    })().catch(() => {});
  }
  return res;
}

// Drops the app files of builds other than the one `html` loads.
async function prune(cache, html) {
  const live = new Set(html.match(/(web|style)-[0-9a-f]+[^"'\s]*/g) || []);
  for (const k of await cache.keys()) {
    const name = new URL(k.url).pathname.slice(1);
    if (/^(web|style)-/.test(name) && !live.has(name)) await cache.delete(k);
  }
}
