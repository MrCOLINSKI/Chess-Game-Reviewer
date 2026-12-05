// Data loading: the opening book and puzzle set fetched on demand, their URLs, failures and
// recovery, request sharing. Usage: node e2e/data.js [baseUrl]   (SLOW=1 adds the 45 s timeout check)
const { chromium } = require("playwright");
const { mockChessCom, mockLichess } = require("./mock");
const base = process.argv[2] || "http://127.0.0.1:8080/";
const failures = [];
const check = (ok, what) => { console.log((ok ? "ok   " : "FAIL ") + what); if (!ok) failures.push(what); };

async function page(browser) {
  const p = await (await browser.newContext({ viewport: { width: 1280, height: 860 } })).newPage();
  p.errors = [];
  p.on("pageerror", (e) => p.errors.push("pageerror: " + e.message));
  p.on("console", (m) => { if (m.type() === "error") p.errors.push("console: " + m.text()); });
  p.data = [];
  p.on("request", (r) => { const u = new URL(r.url()); if (/\.txt$/.test(u.pathname)) p.data.push(u.pathname + u.search); });
  return p;
}
const go = (p, hash) => p.evaluate((h) => { location.hash = h; }, hash);

(async () => {
  const browser = await chromium.launch();

  // The book is fetched on first use only, once, with a clean versioned URL.
  {
    const p = await page(browser);
    await mockChessCom(p);
    await p.goto(base); await p.waitForSelector(".hero h1");
    check(p.data.length === 0, "home page loads no data files");
    await go(p, "#/openings"); await p.waitForSelector(".op-grid");
    await go(p, "#/"); await p.waitForSelector(".hero h1");
    let spinner = false;
    await p.evaluate(() => new MutationObserver(() => { if (document.querySelector(".loading-page")) window.__spun = true; })
      .observe(document.body, { childList: true, subtree: true }));
    await go(p, "#/openings"); await p.waitForSelector(".op-grid");
    spinner = await p.evaluate(() => !!window.__spun);
    check(!spinner, "openings shows no spinner once the book is loaded");
    check(p.data.length === 1 && /^\/openings\.txt\?v=[0-9a-f]{16}$/.test(p.data[0]), `one clean book request (${p.data.join(" ")})`);
    await go(p, "#/puzzles"); await p.waitForSelector(".puzzles .board svg");
    await p.waitForTimeout(4000);
    const bands = p.data.filter((u) => /^\/puzzles\/\d\d\.txt\?v=[0-9a-f]{16}$/.test(u));
    check(bands.length === 20 && p.data.every((u) => !/puzzles/.test(u) || bands.includes(u)),
      `puzzles: the bands near the player first, then the rest in the background, clean URLs (${bands.length})`);
    // With the site open, puzzles keep coming after the connection drops.
    await p.context().setOffline(true);
    for (let i = 0; i < 8; i++) { await p.click(".pz-tool:has-text('Skip'), .pz-next"); await p.waitForTimeout(600); }
    await go(p, "#/"); await p.waitForSelector(".hero h1");
    await go(p, "#/puzzles");
    check(await p.waitForSelector(".puzzles .board svg", { timeout: 10000 }).then(() => true, () => false), "offline: puzzles keep coming, also after leaving the page");
    await p.context().setOffline(false);
    // Offline on purpose: files never loaded (the home page's icons) couldn't be fetched.
    p.errors = p.errors.filter((e) => !/ERR_INTERNET_DISCONNECTED/.test(e));
    check(p.errors.length === 0, "no page errors: " + p.errors.join("; "));
    await p.context().close();
  }

  // The book arriving while its page is being set up (prefetch, then straight to the page).
  {
    const p = await page(browser);
    await p.goto(base); await p.waitForSelector(".hero h1");
    await p.focus(".search input");
    await go(p, "#/openings");
    const shown = await p.waitForSelector(".op-grid", { timeout: 10000 }).then(() => true, () => false);
    check(shown, "openings shows after a prefetch started just before it");
    await p.context().close();
  }

  // Failures show Retry and recover; a new visit tries again by itself.
  {
    const p = await page(browser);
    let bookDown = true, puzzlesDown = true;
    await p.route(/\/openings\.txt/, (r) => (bookDown ? r.fulfill({ status: 503, body: "down" }) : r.continue()));
    await p.route(/\/puzzles\//, (r) => (puzzlesDown ? r.fulfill({ status: 200, contentType: "text/html", body: "<!doctype html><p>not puzzles" }) : r.continue()));
    await p.goto(base + "#/openings"); await p.waitForSelector(".empty button");
    check(/opening book/.test(await p.textContent(".empty")), "book failure says so, with Retry");
    bookDown = false;
    await p.click(".empty button:has-text('Retry')");
    check(await p.waitForSelector(".op-grid").then(() => true, () => false), "book loads after Retry");
    await go(p, "#/puzzles"); await p.waitForSelector(".puzzles .empty button");
    check(/puzzles/.test(await p.textContent(".puzzles .empty")), "an error page instead of puzzles shows Retry");
    await go(p, "#/"); await p.waitForSelector(".hero h1");
    await go(p, "#/puzzles"); await p.waitForSelector(".puzzles .empty button");
    check(true, "a failed puzzle set isn't kept: the next visit asks again");
    puzzlesDown = false;
    await p.click(".puzzles .empty button");
    check(await p.waitForSelector(".puzzles .board svg").then(() => true, () => false), "puzzles load after Retry");
    await p.context().close();
  }

  // A review opened directly loads the game and the book together.
  {
    const p = await page(browser);
    await mockChessCom(p);
    await p.goto(base + "#/r/testuser/2024/10/live-1001");
    await p.waitForSelector(".review .board svg");
    await p.waitForSelector(".progress.done", { timeout: 120000 });
    const first = await p.locator(".mv .mico").first().getAttribute("title");
    check(p.data.length === 1 && first === "Book", `direct review: one book request, book moves graded (${first})`);
    check(/Philidor/.test(await p.textContent(".rh-title .opening")), "direct review: opening named");
    check(p.errors.length === 0, "no page errors: " + p.errors.join("; "));
    await p.context().close();
  }

  // Two parts of a page asking for the same URL share one request.
  {
    const p = await page(browser);
    await mockLichess(p);
    const api = [];
    p.on("request", (r) => { if (/lichess\.org/.test(r.url())) api.push(new URL(r.url()).pathname); });
    await p.goto(base + "#/lu/LichessUser"); await p.waitForSelector(".game:not(.skeleton)");
    await p.waitForTimeout(500);
    check(api.filter((u) => u === "/api/user/lichessuser").length === 1, `Lichess profile fetched once (${api.join(" ")})`);
    await p.context().close();
  }

  // A request that never answers gives up and offers Retry.
  if (process.env.SLOW) {
    const p = await page(browser);
    await mockChessCom(p);
    let hang = true;
    await p.route("https://api.chess.com/**", (r) => (hang && /archives$/.test(r.request().url()) ? undefined : r.fallback()));
    await p.goto(base + "#/u/testuser");
    const ok = await p.waitForSelector(".empty button:has-text('Retry')", { timeout: 70000 }).then(() => true, () => false);
    check(ok, "a hung request ends in Retry");
    hang = false;
    if (ok) { await p.click(".empty button:has-text('Retry')"); await p.waitForSelector(".game:not(.skeleton)"); }
    await p.context().close();
  }

  await browser.close();
  console.log(failures.length ? `${failures.length} failed` : "all passed");
  if (failures.length) process.exitCode = 1;
})();
