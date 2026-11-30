// Playwright helper: serve fake chess.com API responses (the real API is unreachable in CI/sandbox).
const OPERA = `[Event "Live Chess"]
[Site "Chess.com"]
[White "testuser"]
[Black "Duke_Karl"]
[Result "1-0"]
[WhiteElo "1850"]
[BlackElo "1790"]

1. e4 {[%clk 0:09:58]} 1... e5 2. Nf3 d6 3. d4 Bg4 4. dxe5 Bxf3 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7 8. Nc3 c6 9. Bg5 b5 10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8 13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7 16. Qb8+ Nxb8 17. Rd8# 1-0`;

const SCHOLAR = `[White "foo"]
[Black "testuser"]
[Result "1-0"]

1. e4 e5 2. Bc4 Nc6 3. Qh5 Nf6 4. Qxf7# 1-0`;

const FOOLS = `[White "bar"]
[Black "testuser"]
[Result "0-1"]

1. f3 e5 2. g4 Qh4# 0-1`;

function games() {
  const g = (id, pgn, white, black, wr, br, tc, tclass, end, rules = "chess") => ({
    url: `https://www.chess.com/game/live/${id}`, pgn, time_control: tc, end_time: end, rated: true,
    time_class: tclass, rules,
    white: { username: white, rating: 1500, result: wr }, black: { username: black, rating: 1450, result: br },
  });
  return { games: [
    g(1001, OPERA, "testuser", "Duke_Karl", "win", "checkmated", "600", "rapid", 1730000000),
    g(1002, SCHOLAR, "foo", "testuser", "win", "checkmated", "180+2", "blitz", 1730100000),
    g(1003, FOOLS, "bar", "TestUser", "checkmated", "win", "60", "bullet", 1730200000),
    g(1004, "[Variant \"Crazyhouse\"]\n1. e4", "testuser", "zed", "win", "resigned", "180", "blitz", 1730300000, "crazyhouse"),
    g(1005, "[White \"testuser\"]\n[Black \"ghost\"]\n[Result \"1-0\"]\n\n1-0", "testuser", "ghost", "win", "abandoned", "600", "rapid", 1730050000),
  ]};
}

async function mockChessCom(page, opts = {}) {
  await page.route("https://api.chess.com/**", async (route) => {
    const url = route.request().url();
    const json = (obj, status = 200) => route.fulfill({ status, contentType: "application/json",
      headers: { "access-control-allow-origin": "*" }, body: JSON.stringify(obj) });
    if (opts.delayMs) await new Promise((r) => setTimeout(r, opts.delayMs));
    if (/\/player\/nobody/.test(url)) return json({ code: 0, message: "not found" }, 404);
    if (/\/player\/emptyuser\/games\/archives$/.test(url)) return json({ archives: [] });
    if (/\/games\/archives$/.test(url)) {
      const u = url.split("/player/")[1].split("/")[0];
      return json({ archives: [
        `https://api.chess.com/pub/player/${u}/games/2024/09`,
        `https://api.chess.com/pub/player/${u}/games/2024/10`,
      ]});
    }
    if (/\/games\/2024\/10$/.test(url)) return json(games());
    if (/\/games\/2024\/09$/.test(url)) return json({ games: [] });
    if (/\/player\/[^/]+$/.test(url)) return json({ username: url.split("/").pop(), avatar: null });
    return json({}, 404);
  });
}
// Lichess: user profile, NDJSON game export and single-game export.
function lichessGames() {
  const g = (id, pgn, white, black, winner, status, speed, at, extra = {}) => ({
    id, rated: true, variant: "standard", speed, perf: speed, createdAt: at - 600000, lastMoveAt: at, status,
    players: { white: { user: { name: white, id: white.toLowerCase() }, rating: 1720 }, black: { user: { name: black, id: black.toLowerCase() }, rating: 1690 } },
    ...(winner ? { winner } : {}), pgn, clock: { initial: 300, increment: 3, totalTime: 420 }, ...extra,
  });
  return [
    g("OperaGm1", OPERA, "LichessUser", "Duke_Karl", "white", "mate", "blitz", 1730200000000),
    g("Scholar1", SCHOLAR, "foo", "LichessUser", "white", "mate", "rapid", 1730100000000),
    g("Fools001", FOOLS, "bar", "LichessUser", "black", "mate", "classical", 1730000000000),
    g("Zh000001", "[Variant \"Crazyhouse\"]\n1. e4", "LichessUser", "zed", "white", "resign", "blitz", 1729900000000, { variant: "crazyhouse" }),
  ];
}

async function mockLichess(page) {
  await page.route("https://lichess.org/**", async (route) => {
    const url = route.request().url();
    const send = (body, status = 200, type = "application/json") => route.fulfill({ status, contentType: type,
      headers: { "access-control-allow-origin": "*" }, body });
    if (/\/api\/user\/nobody/.test(url)) return send("{}", 404);
    if (/\/api\/user\//.test(url)) return send(JSON.stringify({ id: "lichessuser", username: "LichessUser", createdAt: Date.UTC(2024, 8, 3), title: "FM" }));
    if (/\/api\/games\/user\//.test(url)) {
      const all = lichessGames();
      const since = +(url.match(/since=(\d+)/) || [])[1] || 0, until = +(url.match(/until=(\d+)/) || [])[1] || Infinity;
      const pick = all.filter((g) => g.lastMoveAt >= since && g.lastMoveAt <= until);
      return send(pick.map((g) => JSON.stringify(g)).join("\n") + "\n", 200, "application/x-ndjson");
    }
    const m = url.match(/\/game\/export\/([A-Za-z0-9]+)/);
    if (m) {
      const g = lichessGames().find((x) => x.id === m[1]);
      return g ? send(JSON.stringify(g)) : send("Not found", 404, "text/plain");
    }
    return send("{}", 404);
  });
}
module.exports = { mockChessCom, mockLichess };
