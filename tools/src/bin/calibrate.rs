//! Compares the app's review with chess.com's on real games (not part of the site).
//!
//! Input: a JSON array of chess.com API games (`pgn`, `accuracies`, ratings `wr`/`br`).
//! Every position is analysed like the app does it (fresh hash, MultiPV 2, fixed depth) with a
//! native Stockfish (`STOCKFISH`, default `stockfish`) on several threads; evals are cached
//! next to the output. Output: one JSON line per game and side with chess.com's accuracy and
//! each move's grading inputs, for fitting the accuracy formula.
//!
//! `cargo run -p tools --release --bin calibrate -- games.json out.jsonl [depth] [threads]`
use review_core::cache;
use review_core::pgn::{parse, Game};
use review_core::review::{review, terminal_eval, PosEval};
use review_core::score::Score;
use review_core::uci::collect;
use shakmaty::{CastlingMode, Color, EnPassantMode, Position};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

struct Engine {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Engine {
    fn start() -> Engine {
        let bin = std::env::var("STOCKFISH").unwrap_or_else(|_| "stockfish".into());
        let mut child = Command::new(&bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("can't start {bin}: {e}"));
        let mut e = Engine {
            stdin: child.stdin.take().unwrap(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            _child: child,
        };
        for c in [
            "uci",
            "setoption name Threads value 1",
            "setoption name Hash value 32",
        ] {
            e.send(c);
        }
        e.send("isready");
        e.wait("readyok");
        e
    }
    fn send(&mut self, cmd: &str) {
        writeln!(self.stdin, "{cmd}").expect("engine gone");
    }
    fn wait(&mut self, prefix: &str) -> Vec<String> {
        let mut lines = Vec::new();
        loop {
            let mut l = String::new();
            if self.stdout.read_line(&mut l).expect("engine gone") == 0 {
                panic!("engine exited");
            }
            let l = l.trim_end().to_string();
            let done = l.starts_with(prefix);
            lines.push(l);
            if done {
                return lines;
            }
        }
    }
    /// The same search the app runs for a position (see web/src/engine.rs `analyze`).
    fn analyze(&mut self, game: &Game, ply: usize, depth: u32) -> Option<PosEval> {
        let pos = &game.positions[ply];
        if let Some(t) = terminal_eval(pos) {
            return Some(t);
        }
        let fen = shakmaty::fen::Fen::from_position(pos, EnPassantMode::Legal);
        self.send("ucinewgame");
        self.send("setoption name MultiPV value 2");
        self.send(&format!(
            "setoption name UCI_Chess960 value {}",
            game.mode == CastlingMode::Chess960
        ));
        self.send(&format!("position fen {fen}"));
        self.send(&format!("go depth {depth}"));
        let r = collect(&self.wait("bestmove"));
        let first = r.lines.first()?;
        let turn = pos.turn();
        Some(PosEval {
            score: Score::from_uci(first.score, turn),
            best: r.bestmove.or_else(|| first.pv.first().cloned()),
            second: r.lines.get(1).map(|l| Score::from_uci(l.score, turn)),
        })
    }
}

fn str_field<'a>(v: &'a serde_json::Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args.next().expect("games.json");
    let output = args.next().expect("out.jsonl");
    let depth: u32 = args.next().map_or(14, |d| d.parse().expect("depth"));
    let threads: usize = args.next().map_or(4, |t| t.parse().expect("threads"));
    let games: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(&input).expect("read games")).expect("json");
    let cache_dir = format!("{output}.evals-d{depth}");
    std::fs::create_dir_all(&cache_dir).expect("cache dir");

    let queue = Arc::new(Mutex::new((0..games.len()).collect::<Vec<_>>()));
    let games = Arc::new(games);
    let out = Arc::new(Mutex::new(std::fs::File::create(&output).expect("output")));
    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let (queue, games, out, cache_dir) =
                (queue.clone(), games.clone(), out.clone(), cache_dir.clone());
            std::thread::spawn(move || {
                let mut eng = Engine::start();
                loop {
                    let Some(i) = queue.lock().unwrap().pop() else {
                        return;
                    };
                    let g = &games[i];
                    let Ok(game) = parse(str_field(g, "pgn")) else {
                        continue;
                    };
                    let path = format!("{cache_dir}/{}.txt", cache::game_key(&game));
                    let evals = std::fs::read_to_string(&path)
                        .ok()
                        .and_then(|t| cache::decode(&t, game.positions.len()))
                        .unwrap_or_else(|| {
                            let e: Vec<Option<PosEval>> = (0..game.positions.len())
                                .map(|p| eng.analyze(&game, p, depth))
                                .collect();
                            let _ = std::fs::write(&path, cache::encode(&e));
                            e
                        });
                    let r = review(&game, &evals);
                    let acc = &g["accuracies"];
                    for (color, key, rating) in
                        [(Color::White, "white", "wr"), (Color::Black, "black", "br")]
                    {
                        // Per move: (class, win% for the mover before, after) on the plain curve.
                        let moves: Vec<serde_json::Value> = r
                            .moves
                            .iter()
                            .enumerate()
                            .filter_map(|(k, m)| {
                                let m = m.as_ref().filter(|m| m.color == color)?;
                                let (b, a) = (evals[k].as_ref()?, evals[k + 1].as_ref()?);
                                Some(serde_json::json!([
                                    m.class.name(),
                                    b.score.win_pct_for(color),
                                    a.score.win_pct_for(color),
                                ]))
                            })
                            .collect();
                        let side = if color == Color::White {
                            &r.white
                        } else {
                            &r.black
                        };
                        let line = serde_json::json!({
                            "url": str_field(g, "url"),
                            "tc": str_field(g, "time_class"),
                            "side": key,
                            "rating": g[rating],
                            "chesscom": acc[key],
                            "ours": side.accuracy,
                            "moves": moves,
                        });
                        writeln!(out.lock().unwrap(), "{line}").unwrap();
                    }
                    eprintln!("{} left", queue.lock().unwrap().len());
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
}
