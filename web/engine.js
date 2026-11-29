// Minimal glue between Rust and the Stockfish 19 WASM web workers.
// All parsing and logic lives in Rust; this only moves strings.
//
// One single-threaded engine per spare core, each searching its own
// positions. Measured on a 4-core machine (87-move game, depth 14):
// 3 single-thread engines 7.4 s, one 3-thread engine 57 s. The WASM
// multithreaded build scales badly at review depths, so it isn't used.

const cores = navigator.hardwareConcurrency || 2;
// Leave one core for the page; cap the count so phones don't run out of memory.
const maxSlots = (navigator.deviceMemory || 8) <= 4 ? 2 : 4;
const SLOTS = Math.max(1, Math.min(cores - 1, maxSlots));
const HASH = 32;
const FILE = "stockfish/stockfish-19-lite-single.js";


function makeEngine() {
  const e = { worker: null, ready: null, chain: Promise.resolve(), current: null };

  e.reset = () => {
    if (e.worker) { try { e.worker.terminate(); } catch (_) {} }
    e.worker = null;
    e.ready = null;
  };

  e.boot = () => {
    if (e.ready) return e.ready;
    e.ready = new Promise((resolve, reject) => {
      let w;
      try {
        w = new Worker(FILE);
      } catch (err) {
        reject(String(err));
        return;
      }
      e.worker = w;
      const timer = setTimeout(() => reject("Engine took too long to load"), 30000);
      w.onerror = (ev) => {
        clearTimeout(timer);
        const msg = "Engine crashed: " + (ev.message || "unknown error");
        reject(msg); // no-op once booted, so reset here too
        if (e.current) e.current(msg);
        if (e.worker === w) e.reset();
      };
      const onMsg = (ev) => {
        if (ev.data === "readyok") {
          clearTimeout(timer);
          w.removeEventListener("message", onMsg);
          resolve();
        }
      };
      w.addEventListener("message", onMsg);
      w.postMessage("uci");
      w.postMessage("setoption name Hash value " + HASH);
      w.postMessage("isready");
    });
    e.ready.catch(() => e.reset());
    return e.ready;
  };

  return e;
}

const engines = Array.from({ length: SLOTS }, makeEngine);

/// How many searches can run at once.
export function sf_slots() { return SLOTS; }

// Start the first engine before it's needed; the rest boot on their first search,
// so a visitor who never opens a review doesn't compile several engines.
export function sf_warmup() { engines[0].boot().catch(() => {}); }

export function sf_stop() {
  for (const e of engines) if (e.worker) e.worker.postMessage("stop");
}

// Runs one search on engine `e`: sends `cmds`, resolves with every info/bestmove
// line; rejects if the engine dies or stops answering.
function search(e, cmds, movetime) {
  const run = () => e.boot().then(() => new Promise((resolve, reject) => {
    const lines = [];
    const w = e.worker;
    const done = (fn, v) => {
      clearTimeout(watchdog);
      w.removeEventListener("message", onMsg);
      e.current = null;
      fn(v);
    };
    const watchdog = setTimeout(() => {
      e.reset();
      done(reject, "Engine stopped responding");
    }, movetime + 20000);
    e.current = (msg) => done(reject, msg);
    const onMsg = (ev) => {
      const l = typeof ev.data === "string" ? ev.data : "";
      if (l.startsWith("info") && l.includes(" score ")) {
        lines.push(l);
      } else if (l.startsWith("bestmove")) {
        lines.push(l);
        done(resolve, lines);
      }
    };
    w.addEventListener("message", onMsg);
    for (const c of cmds) w.postMessage(c);
  }));
  const p = e.chain.then(run, run);
  e.chain = p.catch(() => {});
  return p;
}

// Full-strength analysis of one position on engine `slot`.
export function sf_analyze(fen, depth, movetime, multipv, chess960, slot) {
  return search(engines[slot], [
    // Fresh hash per search: grades then don't depend on which engine searched what
    // before, so re-running a review gives the same result (measured: same median time).
    "ucinewgame",
    "setoption name UCI_LimitStrength value false",
    "setoption name MultiPV value " + multipv,
    "setoption name UCI_Chess960 value " + (chess960 ? "true" : "false"),
    "position fen " + fen,
    "go depth " + depth + " movetime " + movetime,
  ], movetime);
}

// A move from Stockfish playing at roughly `elo` (1320-3190), for games against it.
export function sf_play(fen, elo, movetime) {
  return search(engines[0], [
    "setoption name UCI_LimitStrength value true",
    "setoption name UCI_Elo value " + elo,
    "setoption name MultiPV value 1",
    "setoption name UCI_Chess960 value false",
    "position fen " + fen,
    "go movetime " + movetime,
  ], movetime);
}
