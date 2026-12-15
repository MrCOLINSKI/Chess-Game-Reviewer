// Profiles: create on one device, sign in on another, progress merges both ways.
// Needs the API: npx wrangler pages dev web/dist --kv PROFILES --port 8790
// (fresh state each run: profiles per address are limited to 5 an hour)
// Usage: node e2e/profile.js [baseUrl]
const { chromium } = require("playwright");
const base = process.argv[2] || "http://localhost:8790/";
const failures = [];
const check = (ok, what) => { console.log((ok ? "ok   " : "FAIL ") + what); if (!ok) failures.push(what); };

async function device(browser, store) {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 800 } });
  await ctx.addInitScript((s) => { if (!sessionStorage.seeded) { sessionStorage.seeded = 1; for (const [k, v] of Object.entries(s)) localStorage.setItem(k, v); } }, store);
  const p = await ctx.newPage();
  p.errors = [];
  p.on("pageerror", (e) => p.errors.push(e.message));
  await p.goto(base + "#/account");
  await p.waitForSelector(".acct h1");
  return p;
}
const ls = (p, k) => p.evaluate((k) => localStorage.getItem(k), k);
async function enter(p, name, pass, create) {
  if (create) await p.click("text=New here? Create a profile");
  await p.fill("input[autocomplete=username]", name);
  await p.fill("input[type=password]", pass);
  await p.click("button[type=submit]");
}

(async () => {
  const browser = await chromium.launch();
  const name = "e2e" + Date.now().toString(36);
  const a = await device(browser, { crs_mem: "italian/0:2:20000", op_learned: "4,7", puz_rating: "1100", puz_played: "30", depth: "14" });
  check(await a.isVisible("text=Sign in"), "signed out: sign-in form");
  check(await a.isDisabled("button[type=submit]"), "submit disabled until valid");
  await enter(a, name, "correct horse", true);
  await a.waitForSelector("text=Progress synced");
  check((await a.textContent(".acct-who")).includes(name), "signed in after creating");
  check(await a.isVisible(".profile-btn.on"), "top bar shows signed in");

  const b = await device(browser, { crs_mem: "ruy/1:1:20001", op_learned: "7,9", puz_rating: "800", puz_played: "5" });
  await enter(b, name, "wrong password!", false);
  await b.waitForSelector("text=Wrong username or password");
  check(true, "wrong password refused");
  await enter(b, name.toUpperCase(), "correct horse", false);
  await b.waitForSelector("text=Progress synced");
  check((await ls(b, "op_learned")) === "4,7,9", "B got learned openings merged");
  check((await ls(b, "crs_mem")).includes("italian/0:2:20000") && (await ls(b, "crs_mem")).includes("ruy/1:1:20001"), "B has both devices' course lines");
  check((await ls(b, "puz_rating")) === "1100", "B took the puzzle rating with more games");
  check((await ls(b, "depth")) === null, "preferences stay per device");

  // A picks up B's additions on its next sync.
  await a.click("text=Sync now");
  await a.waitForFunction(() => localStorage.getItem("op_learned") === "4,7,9", null, { timeout: 10000 }).then(() => check(true, "A got B's progress"), () => check(false, "A got B's progress"));

  // Signed in across a reload; sign out keeps local progress.
  await b.reload(); await b.waitForSelector(".acct-who");
  check(true, "session survives reload");
  await b.click("text=Sign out"); await b.waitForSelector("text=Sign in");
  check((await ls(b, "op_learned")) === "4,7,9", "sign out keeps this device's progress");

  // Delete: A's session ends; the name can't sign in any more.
  a.on("dialog", (d) => d.accept());
  await a.click("text=Delete profile"); await a.waitForSelector("text=Sign in");
  await enter(b, name, "correct horse", false);
  await b.waitForSelector("text=Wrong username or password");
  check(true, "deleted profile can't sign in");

  for (const p of [a, b]) check(p.errors.length === 0, "no page errors " + p.errors.join(" | "));
  await browser.close();
  if (failures.length) { console.log(failures.length + " failed"); process.exit(1); }
  console.log("all passed");
})();
