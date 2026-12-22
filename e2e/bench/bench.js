#!/usr/bin/env node
// Page speed benchmark: a slow phone on a slow connection, measured the same way every run.
//
//   cd web && trunk build --release && cd .. && node e2e/bench/bench.js [--runs 3] [--port 8102]
//   node e2e/bench/bench.js --only home-cold,review-sample   (some scenarios)
//   node e2e/bench/bench.js --json out.json                   (also write the numbers)
//
// Serves web/dist itself (brotli and cache headers as the live site sends them) over a link
// as slow as DevTools' "Fast 3G" (the server holds each response back by the round trip and
// sends all of them through one shared 1.44 Mbit/s pipe, so the engine a worker downloads and
// the service worker's own fetches are slowed too, which DevTools' throttling leaves alone),
// runs Chromium with the page's CPU slowed 4x, and stubs api.chess.com
// (the browser here has no internet; the e2e crate's mock has the same games). Each
// scenario runs in a fresh browser profile; the medians of --runs runs are printed in ms.
//
// Limits: plain HTTP/1.1 (the live site speaks HTTP/2), so at most 6 files load at once; the
// API stub answers after a fixed delay, and the 4x CPU slowdown applies to the
// page's main thread (the engine's worker runs at full speed).
"use strict";
const http = require("http");
const fs = require("fs");
const path = require("path");
const zlib = require("zlib");
const { chromium } = require("playwright");

const args = process.argv.slice(2);
const opt = (name, def) => {
  const i = args.indexOf("--" + name);
  return i >= 0 ? args[i + 1] : def;
};
const RUNS = Number(opt("runs", 3));
const PORT = Number(opt("port", 8102));
const ONLY = opt("only", "");
const JSON_OUT = opt("json", "");
const DIST = path.resolve(opt("dist", path.join(__dirname, "../../web/dist")));
const CPU = Number(opt("cpu", 4));
// DevTools' "Fast 3G" preset: round trip (ms) and download speed (bytes/s).
const RTT_MS = Number(opt("rtt", 562.5));
const RATE = Number(opt("rate", 180000));
const API_DELAY_MS = 400;
const PICK_MS = 3000;

// --- Static server: the live site's encoding and caching (web/_headers, precompress) ---
const TYPES = {
  ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".wasm": "application/wasm",
  ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png", ".txt": "text/plain; charset=utf-8",
  ".bin": "application/octet-stream", ".json": "application/json", ".webmanifest": "application/manifest+json",
};
const IMMUTABLE = /^\/(web-|style-|stockfish\/|puzzles\/|openings\.txt|master_book\.bin)/;
const WEEK = /^\/(icons|brand)\//;
const COMPRESS = /\.(html|js|wasm|css|svg|txt|bin|json)$/;
const brCache = new Map();
function serve(req, res) {
  let p = decodeURIComponent(new URL(req.url, "http://x").pathname);
  if (p === "/") p = "/index.html";
  const file = path.join(DIST, path.normalize(p));
  if (!file.startsWith(DIST) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) {
    res.writeHead(404, { "Content-Type": "text/plain" });
    return res.end("not found");
  }
  const ext = path.extname(file);
  const headers = {
    "Content-Type": TYPES[ext] || "application/octet-stream",
    "Cache-Control": IMMUTABLE.test(p) ? "public, max-age=31536000, immutable"
      : WEEK.test(p) ? "public, max-age=604800" : "no-cache",
  };
  let body = fs.readFileSync(file);
  if (COMPRESS.test(file) && /\bbr\b/.test(req.headers["accept-encoding"] || "")) {
    const key = file + ":" + fs.statSync(file).mtimeMs;
    if (!brCache.has(key)) {
      brCache.set(key, zlib.brotliCompressSync(body, { params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 11 } }));
    }
    body = brCache.get(key);
    headers["Content-Encoding"] = "br";
  }
  headers["Content-Length"] = body.length;
  if (process.env.BENCH_DEBUG) {
    const t = Date.now();
    console.log("    server", t % 100000, p, body.length);
    res.on("finish", () => console.log("    server done", Date.now() % 100000, p, Date.now() - t, "ms"));
  }
  setTimeout(() => {
    res.writeHead(200, headers);
    send(res, body);
  }, RTT_MS);
}

// One shared link: each 16 kB chunk waits for its turn at RATE bytes/s.
let linkFree = 0;
function send(res, body, off = 0) {
  if (off >= body.length) return res.end();
  const n = Math.min(16384, body.length - off);
  const at = Math.max(Date.now(), linkFree) + (n / RATE) * 1000;
  linkFree = at;
  setTimeout(() => {
    res.write(body.subarray(off, off + n));
    send(res, body, off + n);
  }, at - Date.now());
}

// --- chess.com stub (e2e/src/mock.rs) ---
const OPERA = `[Event "Live Chess"]
[Site "Chess.com"]
[White "testuser"]
[Black "Duke_Karl"]
[Result "1-0"]
[WhiteElo "1850"]
[BlackElo "1790"]

1. e4 e5 2. Nf3 d6 3. d4 Bg4 4. dxe5 Bxf3 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7 8. Nc3 c6 9. Bg5 b5 10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8 13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7 16. Qb8+ Nxb8 17. Rd8# 1-0`;
function ccGame(id, pgn, white, black, wr, br, tc, cls, end) {
  return {
    url: `https://www.chess.com/game/live/${id}`, pgn, time_control: tc, end_time: end, rated: true,
    time_class: cls, rules: "chess", white: { username: white, rating: 1500, result: wr },
    black: { username: black, rating: 1450, result: br },
  };
}
// A month with many games, so the list's own rendering shows up in the numbers.
function ccMonth() {
  const games = [ccGame(1001, OPERA, "testuser", "Duke_Karl", "win", "checkmated", "600", "rapid", 1730000000)];
  for (let i = 0; i < 120; i++) {
    games.push(ccGame(2000 + i, OPERA.replace("Duke_Karl", "rival" + i), "testuser", "rival" + i,
      i % 2 ? "win" : "resigned", i % 2 ? "resigned" : "win", "180+2", "blitz", 1729000000 + i * 3600));
  }
  return { games };
}
function chesscomStub(url) {
  const u = new URL(url);
  const p = u.pathname;
  const user = (p.split("/player/")[1] || "").split("/")[0];
  if (p.endsWith("/games/archives")) {
    return { archives: [9, 10].map((m) => `https://api.chess.com/pub/player/${user}/games/2024/${String(m).padStart(2, "0")}`) };
  }
  if (p.endsWith("/games/2024/10")) return ccMonth();
  if (p.endsWith("/games/2024/09")) return { games: [] };
  if (user && !p.split("/player/")[1].includes("/")) return { username: user, avatar: null, status: "basic" };
  return null;
}

// --- Measurement helpers ---
// Marks the time (performance.now()) each watched selector first matches.
const INIT = `
  window.__marks = {}; window.__watch = []; window.__long = [];
  window.__mark = (name, sel) => { window.__watch.push([name, sel]); check(); };
  function check() {
    for (const [name, sel] of window.__watch) {
      if (!(name in window.__marks) && document.querySelector(sel)) window.__marks[name] = performance.now();
    }
  }
  new MutationObserver(check).observe(document, { childList: true, subtree: true, attributes: true });
  try {
    new PerformanceObserver((l) => { for (const e of l.getEntries()) window.__long.push([e.startTime, e.duration]); })
      .observe({ type: "longtask", buffered: true });
  } catch (e) {}
`;

async function newPage(browser) {
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  await context.addInitScript(INIT);
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => { if (/panicked at/.test(m.text())) errors.push(m.text()); });
  const cdp = await context.newCDPSession(page);
  await cdp.send("Network.enable");
  // The API stub goes through DevTools' Fetch domain: Playwright's own routing would turn off
  // the HTTP cache and the service worker, which the warm numbers depend on.
  await cdp.send("Fetch.enable", { patterns: [{ urlPattern: "https://api.chess.com/*" }, { urlPattern: "https://lichess.org/*" }] });
  cdp.on("Fetch.requestPaused", async (e) => {
    await new Promise((r) => setTimeout(r, API_DELAY_MS));
    const body = chesscomStub(e.request.url);
    await cdp.send("Fetch.fulfillRequest", {
      requestId: e.requestId,
      responseCode: body ? 200 : 404,
      responseHeaders: [{ name: "Content-Type", value: "application/json" }, { name: "Access-Control-Allow-Origin", value: "*" }],
      body: Buffer.from(JSON.stringify(body || {})).toString("base64"),
    }).catch(() => {});
  });
  await cdp.send("Emulation.setCPUThrottlingRate", { rate: CPU });
  let bytes = 0;
  cdp.on("Network.loadingFinished", (e) => { bytes += e.encodedDataLength; });
  if (process.env.BENCH_DEBUG) {
    cdp.on("Network.responseReceived", (e) => console.log("   ", Math.round(e.timestamp * 1000) % 100000, e.response.fromServiceWorker ? "sw" : e.response.fromDiskCache ? "disk" : "net", e.response.encodedDataLength, e.response.url.slice(0, 80)));
  }
  return { context, page, errors, cdp, bytes: () => bytes, resetBytes: () => { bytes = 0; } };
}

const marks = (page) => page.evaluate(() => window.__marks);
async function waitMark(page, name, timeout = 120000) {
  await page.waitForFunction((n) => n in window.__marks, name, { timeout, polling: 100 });
  return (await marks(page))[name];
}
const now = (page) => page.evaluate(() => performance.now());
// Main-thread time blocked beyond 50 ms per task (TBT) between two times.
const blocking = (page, from, to) => page.evaluate(([a, b]) => window.__long
  .filter(([s]) => s >= a && s <= b).reduce((t, [, d]) => t + Math.max(0, d - 50), 0), [from, to]);

const URL0 = `http://127.0.0.1:${PORT}/`;

async function loadHome(t) {
  await t.page.goto(URL0 + "#/", { waitUntil: "commit" });
  await t.page.evaluate(() => window.__mark("interactive", ".hero h1"));
  const interactive = await waitMark(t.page, "interactive");
  const [fcp, wasm] = await t.page.evaluate(() => [
    performance.getEntriesByName("first-contentful-paint")[0]?.startTime ?? -1,
    performance.getEntriesByType("resource").find((e) => /web-.*\.wasm/.test(e.name))?.responseEnd ?? -1,
  ]);
  return { fcp, wasm, interactive };
}

// Time from setting a route until `sel` shows, in a page that has the app running.
async function routeTime(t, hash, sel) {
  const t0 = await now(t.page);
  await t.page.evaluate(([h, s]) => { window.__mark("route", s); location.hash = h; }, [hash, sel]);
  const shown = (await waitMark(t.page, "route")) - t0;
  if (process.env.BENCH_DEBUG) await debugTimeline(t, t0);
  return shown;
}

// BENCH_DEBUG=1: what loaded and which long tasks ran after t0 (ms from t0).
async function debugTimeline(t, t0) {
  const d = await t.page.evaluate((t0) => ({
    files: performance.getEntriesByType("resource").filter((e) => e.startTime >= t0)
      .map((e) => [e.name.replace(location.origin, "").slice(0, 40), Math.round(e.startTime - t0), Math.round(e.responseEnd - t0)]),
    long: window.__long.filter(([s]) => s >= t0).map(([s, d]) => [Math.round(s - t0), Math.round(d)]),
  }), t0);
  console.log("    files [name, start, end]:", JSON.stringify(d.files));
  console.log("    long tasks [start, ms]:", JSON.stringify(d.long));
}

async function reviewTimes(t, t0) {
  await t.page.evaluate(() => { window.__mark("board", ".review .board svg"); window.__mark("grade", ".mv .mico"); window.__mark("done", ".progress.done, .rh-retry"); });
  const board = (await waitMark(t.page, "board", 300000)) - t0;
  const grade = await waitMark(t.page, "grade", 300000);
  const done = await waitMark(t.page, "done", 600000);
  const grades = await t.page.evaluate(() => [...document.querySelectorAll(".mv .mico")].map((e) => e.title).join(","));
  return { board, firstGrade: grade - t0, finished: done - t0, tbt: await blocking(t.page, t0, done), grades };
}

const SCENARIOS = {
  "home-cold": async (t) => {
    const r = await loadHome(t);
    return { fcp: r.fcp, wasmLoaded: r.wasm, interactive: r.interactive, kB: Math.round(t.bytes() / 1024) };
  },
  "home-warm": async (t) => {
    await loadHome(t);
    // The service worker has kept the page and its build.
    await t.page.waitForFunction(async () => {
      if (!navigator.serviceWorker.controller) return false;
      const keys = await (await caches.open("hindsight")).keys();
      return keys.some((k) => /web-.*\.wasm/.test(k.url));
    }, null, { timeout: 60000, polling: 250 });
    t.resetBytes();
    await t.page.goto("about:blank");
    const r = await loadHome(t);
    return { fcp: r.fcp, interactive: r.interactive, kB: Math.round(t.bytes() / 1024) };
  },
  "games-list": async (t) => {
    await loadHome(t);
    const t0 = await now(t.page);
    await t.page.evaluate(() => window.__mark("list", ".game:not(.skeleton)"));
    await t.page.fill(".search input", "testuser");
    await t.page.click(".search button");
    const list = (await waitMark(t.page, "list")) - t0;
    const tbt = await blocking(t.page, t0, t0 + list);
    // "Show more": another page of rows under the first.
    const n = await t.page.locator(".game").count();
    const t1 = await now(t.page);
    await t.page.click(".btn.more");
    await t.page.waitForFunction((n) => document.querySelectorAll(".game").length > n, n, { timeout: 60000, polling: "raf" });
    const more = (await now(t.page)) - t1;
    if (process.env.BENCH_DEBUG) console.log("    long tasks (start-t0, ms):", JSON.stringify(await t.page.evaluate((t0) => window.__long.filter(([s]) => s > t0).map(([s, d]) => [Math.round(s - t0), Math.round(d)]), t0)), "t1-t0", Math.round(t1 - t0));
    return { list, tbt, more };
  },
  "review-sample": async (t) => {
    await loadHome(t);
    const t0 = await now(t.page);
    await t.page.click(".sample-link");
    return reviewTimes(t, t0);
  },
  "review-chesscom": async (t) => {
    await loadHome(t);
    await t.page.goto(URL0 + "#/u/testuser", { waitUntil: "commit" });
    await t.page.waitForSelector(".game:not(.skeleton)", { timeout: 60000 });
    const t0 = await now(t.page);
    await t.page.click(".game >> text=Duke_Karl");
    return reviewTimes(t, t0);
  },
  "puzzles": async (t) => {
    await loadHome(t);
    return { board: await routeTime(t, "#/puzzles", ".puzzles .board svg") };
  },
  "openings": async (t) => {
    await loadHome(t);
    return { grid: await routeTime(t, "#/openings", ".op-grid") };
  },
  "play": async (t) => {
    await loadHome(t);
    const setup = await routeTime(t, "#/play", ".pl-start");
    await t.page.click(".pl-side .site-opt >> text=Black");
    // A few seconds to pick a strength and a colour, as people do.
    await t.page.waitForTimeout(PICK_MS);
    const t0 = await now(t.page);
    await t.page.evaluate(() => window.__mark("move", ".pl-moves li"));
    await t.page.click(".pl-start");
    return { setup, firstMove: (await waitMark(t.page, "move")) - t0 };
  },
};

function median(xs) {
  const s = [...xs].sort((a, b) => a - b);
  return s.length % 2 ? s[(s.length - 1) / 2] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2;
}

(async () => {
  if (!fs.existsSync(path.join(DIST, "index.html"))) throw new Error(`no build in ${DIST}`);
  const server = http.createServer(serve).listen(PORT, "127.0.0.1");
  const browser = await chromium.launch();
  const names = ONLY ? ONLY.split(",") : Object.keys(SCENARIOS);
  const wasm = fs.readdirSync(DIST).find((f) => /^web-.*\.wasm$/.test(f));
  const wasmBytes = fs.readFileSync(path.join(DIST, wasm));
  const out = {
    wasm: { raw: wasmBytes.length, br: zlib.brotliCompressSync(wasmBytes, { params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 11 } }).length },
    cpu: CPU, runs: RUNS, results: {},
  };
  console.log(`wasm ${(out.wasm.raw / 1024).toFixed(0)} kB raw, ${(out.wasm.br / 1024).toFixed(0)} kB brotli; CPU ${CPU}x slower, ${RTT_MS} ms round trip, ${RATE / 1000} kB/s; ${RUNS} runs, medians in ms`);
  for (const name of names) {
    const runs = [];
    let grades;
    for (let i = 0; i < RUNS; i++) {
      const t = await newPage(browser);
      try {
        const r = await SCENARIOS[name](t);
        if (r.grades) {
          if (grades !== undefined && grades !== r.grades) console.log(`  ${name}: grades differ between runs`);
          grades = r.grades;
          delete r.grades;
        }
        if (t.errors.length) console.log(`  ${name}: page errors: ${t.errors.join(" | ")}`);
        runs.push(r);
      } catch (e) {
        console.log(`  ${name} run ${i + 1} failed: ${e.message.split("\n")[0]}`);
      } finally {
        await t.context.close();
      }
    }
    if (!runs.length) continue;
    const med = {};
    for (const k of Object.keys(runs[0])) med[k] = Math.round(median(runs.map((r) => r[k])));
    out.results[name] = { median: med, runs, grades };
    console.log(`${name.padEnd(16)} ${Object.entries(med).map(([k, v]) => `${k} ${v}`).join("  ")}`);
    if (grades) console.log(`${"".padEnd(16)} grades ${grades.split(",").filter(Boolean).length}: ${grades.slice(0, 120)}`);
  }
  if (JSON_OUT) fs.writeFileSync(JSON_OUT, JSON.stringify(out, null, 2));
  await browser.close();
  server.close();
})().catch((e) => { console.error(e); process.exit(1); });
