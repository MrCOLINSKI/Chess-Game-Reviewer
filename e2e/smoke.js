// Usage: node e2e/smoke.js [baseUrl]
const { chromium } = require("playwright");
const { mockChessCom } = require("./mock");
const base = process.argv[2] || "http://127.0.0.1:8080/";
const shots = process.env.SHOT_DIR || ".";
(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1360, height: 900 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push("pageerror: " + e.message));
  page.on("console", (m) => {
    if (m.type() !== "error") return;
    // A month without games is a 404 from the chess.com API (the app reads it as "no games";
    // the current month is fetched early on purpose). Missing site files still fail the test.
    if (/api\.chess\.com/.test(m.location().url || "") && /status of 404/.test(m.text())) return;
    errors.push("console: " + m.text());
  });
  await mockChessCom(page);
  await page.goto(base);
  await page.fill(".search input", "TestUser");
  await page.click(".search button");
  await page.waitForSelector(".game:not(.skeleton)");
  const games = await page.locator(".game").count();
  console.log("games:", games);
  if (games !== 5) errors.push(`expected 5 games, got ${games}`);
  await page.screenshot({ path: shots + "/games.png" });
  await page.click(".game:has-text(\"Duke_Karl\")");
  await page.waitForSelector(".board svg");
  await page.waitForSelector(".progress.done", { timeout: 120000 });
  console.log("progress:", await page.textContent(".ptext"));
  await page.keyboard.press("End");
  console.log("comment:", await page.textContent(".comment"));
  console.log("acc:", await page.locator(".acc-num").allTextContents());
  await page.screenshot({ path: shots + "/review.png" });
  for (let i = 0; i < 9; i++) await page.keyboard.press("ArrowLeft");
  await page.screenshot({ path: shots + "/review-mid.png" });
  console.log("mid comment:", await page.textContent(".comment"));
  console.log("classes:", (await page.locator(".mv .mico").evaluateAll((els) => els.map((e) => e.title))).join(","));
  console.log("errors:", errors);
  if (errors.length) process.exitCode = 1;
  await browser.close();
})();
