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

const LABEL = "Stockfish 19 · " + SLOTS + " engine" + (SLOTS > 1 ? "s" : "");
let mode = "loading";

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
          mode = LABEL;
          resolve();
        }
      };
      w.addEventListener("message", onMsg);
      w.postMessage("uci");
      w.postMessage("setoption name Hash value " + HASH);
      w.postMessage("setoption name MultiPV value 2");
      w.postMessage("isready");
    });
    e.ready.catch(() => e.reset());
    return e.ready;
  };

  return e;
}

const engines = Array.from({ length: SLOTS }, makeEngine);

export function sf_mode() { return mode; }

/// How many searches can run at once.
export function sf_slots() { return SLOTS; }

// Start the first engine before it's needed; the rest boot on their first search,
// so a visitor who never opens a review doesn't compile several engines.
export function sf_warmup() { engines[0].boot().catch(() => {}); }

// Queued behind any running search so the hash is never cleared mid-search.
export function sf_new_game() {
  for (const e of engines) {
    const run = () => { if (e.worker) e.worker.postMessage("ucinewgame"); };
    e.chain = e.chain.then(run, run);
  }
}

export function sf_stop() {
  for (const e of engines) if (e.worker) e.worker.postMessage("stop");
}

// Resolves with every info/bestmove line of one search on engine `slot`;
// rejects if the engine dies or stops answering.
export function sf_analyze(fen, depth, movetime, chess960, slot) {
  const e = engines[slot];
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
    w.postMessage("setoption name UCI_Chess960 value " + (chess960 ? "true" : "false"));
    w.postMessage("position fen " + fen);
    w.postMessage("go depth " + depth + " movetime " + movetime);
  }));
  const p = e.chain.then(run, run);
  e.chain = p.catch(() => {});
  return p;
}
