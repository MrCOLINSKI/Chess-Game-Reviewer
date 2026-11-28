// Minimal glue between Rust and the Stockfish 19 WASM web worker.
// All parsing and logic lives in Rust; this only moves strings.
let worker = null;
let ready = null;
let chain = Promise.resolve();
let mode = "loading";

function boot() {
  if (ready) return ready;
  const cores = navigator.hardwareConcurrency || 1;
  const mt = self.crossOriginIsolated === true && cores > 1;
  // Leave one core for the page itself.
  const threads = mt ? Math.max(1, Math.min(cores - 1, 8)) : 1;
  const file = mt ? "stockfish/stockfish-19-lite.js" : "stockfish/stockfish-19-lite-single.js";
  ready = new Promise((resolve, reject) => {
    try {
      worker = new Worker(file);
    } catch (e) {
      reject(String(e));
      return;
    }
    const timer = setTimeout(() => reject("Engine took too long to load"), 30000);
    const me = worker;
    worker.onerror = (e) => {
      clearTimeout(timer);
      const msg = "Engine crashed: " + (e.message || "unknown error");
      reject(msg); // no-op once booted, so reset here too
      if (current) current(msg);
      if (worker === me) reset();
    };
    const onMsg = (e) => {
      if (e.data === "readyok") {
        clearTimeout(timer);
        worker.removeEventListener("message", onMsg);
        mode = "Stockfish 19 · " + threads + " thread" + (threads > 1 ? "s" : "");
        resolve();
      }
    };
    worker.addEventListener("message", onMsg);
    worker.postMessage("uci");
    if (mt) worker.postMessage("setoption name Threads value " + threads);
    worker.postMessage("setoption name Hash value 64");
    worker.postMessage("setoption name MultiPV value 2");
    worker.postMessage("isready");
  });
  ready.catch(() => reset());
  return ready;
}

let current = null; // rejecter of the search in flight

function reset() {
  if (worker) { try { worker.terminate(); } catch (_) {} }
  worker = null;
  ready = null;
}

export function sf_mode() { return mode; }

// Start downloading/initialising the engine before it's needed.
export function sf_warmup() { boot().catch(() => {}); }

// Queued behind any running search so the hash is never cleared mid-search.
export function sf_new_game() {
  const run = () => { if (worker) worker.postMessage("ucinewgame"); };
  chain = chain.then(run, run);
}

export function sf_stop() {
  if (worker) worker.postMessage("stop");
}

// Resolves with every info/bestmove line of one search; rejects if the
// engine dies or stops answering.
export function sf_analyze(fen, depth, movetime, chess960) {
  const run = () => boot().then(() => new Promise((resolve, reject) => {
    const lines = [];
    const w = worker;
    const done = (fn, v) => {
      clearTimeout(watchdog);
      w.removeEventListener("message", onMsg);
      current = null;
      fn(v);
    };
    const watchdog = setTimeout(() => {
      reset();
      done(reject, "Engine stopped responding");
    }, movetime + 20000);
    current = (msg) => done(reject, msg);
    const onMsg = (e) => {
      const l = typeof e.data === "string" ? e.data : "";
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
  const p = chain.then(run, run);
  chain = p.catch(() => {});
  return p;
}
