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
  const file = mt ? "stockfish/stockfish-19-lite.js" : "stockfish/stockfish-19-lite-single.js";
  ready = new Promise((resolve, reject) => {
    try {
      worker = new Worker(file);
    } catch (e) {
      reject(String(e));
      return;
    }
    const timer = setTimeout(() => reject("Engine took too long to load"), 30000);
    worker.onerror = (e) => {
      clearTimeout(timer);
      reject("Engine failed to load: " + (e.message || "unknown error"));
    };
    const onMsg = (e) => {
      if (e.data === "readyok") {
        clearTimeout(timer);
        worker.removeEventListener("message", onMsg);
        const threads = mt ? Math.max(1, Math.min(cores - 1, 8)) : 1;
        mode = "Stockfish 19 · " + threads + " thread" + (threads > 1 ? "s" : "");
        resolve();
      }
    };
    worker.addEventListener("message", onMsg);
    worker.postMessage("uci");
    if (mt) worker.postMessage("setoption name Threads value " + Math.max(1, Math.min(cores - 1, 8)));
    worker.postMessage("setoption name Hash value 64");
    worker.postMessage("setoption name MultiPV value 2");
    worker.postMessage("isready");
  });
  ready.catch(() => { ready = null; worker = null; });
  return ready;
}

export function sf_mode() { return mode; }

// Queued behind any running search so the hash is never cleared mid-search.
export function sf_new_game() {
  const run = () => { if (worker) worker.postMessage("ucinewgame"); };
  chain = chain.then(run, run);
}

export function sf_stop() {
  if (worker) worker.postMessage("stop");
}

// Resolves with every info/bestmove line of one search.
export function sf_analyze(fen, depth, movetime, chess960) {
  const run = () => boot().then(() => new Promise((resolve) => {
    const lines = [];
    const onMsg = (e) => {
      const l = typeof e.data === "string" ? e.data : "";
      if (l.startsWith("info") && l.includes(" score ")) {
        lines.push(l);
      } else if (l.startsWith("bestmove")) {
        worker.removeEventListener("message", onMsg);
        lines.push(l);
        resolve(lines);
      }
    };
    worker.addEventListener("message", onMsg);
    worker.postMessage("setoption name UCI_Chess960 value " + (chess960 ? "true" : "false"));
    worker.postMessage("position fen " + fen);
    worker.postMessage("go depth " + depth + " movetime " + movetime);
  }));
  const p = chain.then(run, run);
  chain = p.catch(() => {});
  return p;
}
