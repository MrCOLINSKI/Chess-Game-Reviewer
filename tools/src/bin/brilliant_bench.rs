//! Measures Brilliant detection against chess.com's own labels (not part of the site).
//!
//! Input: a CSV of chess.com review moves (`game_id,ply,uci,chesscom_class,...`, plies in
//! order from the standard start). Every position a Brilliant could hinge on is analysed with
//! the engine in `STOCKFISH` (MultiPV 3, fresh hash, fixed depth), and the raw lines are
//! cached per game, so the scoring pass can be re-run instantly.
//!
//! `RATINGS=ratings.csv` (`id,welo,belo`) gives the players' ratings, which the grades depend on.
//! `SWAP_MISS_BLUNDER=1` is needed for the 77,696-move strong-player set: it has the names of
//! those two classes the wrong way round (its "misses" start level and end lost).
//!
//! `cargo run -p tools --release --bin brilliant_bench -- <mode> …`, modes:
//!   analyze  moves.csv cache/ [depth] [threads]        engine lines for every candidate
//!   deep     moves.csv cache/ deep/ depth threads      deeper re-search near Brilliants
//!   score    moves.csv cache/ [test-ids.csv]           Brilliant precision and recall
//!   features moves.csv cache/ out.csv [test-ids.csv]   model inputs for core/src/brilliant.rs
//!   classes  moves.csv cache/ out.csv [test-ids.csv]   every move's inputs, for all classes
//!   book     moves.csv counts.tsv [test-ids.csv]       Book labels against `book_stats` counts
//!   convert  games.json moves.csv                      labelled games to the moves CSV
//!   time     moves.csv cache/                          how long review() takes on them
use review_core::brilliant as br;
use review_core::pgn::{parse, Game};
use review_core::review::{game_eval, review, terminal_eval, Class, PosEval};
use review_core::score::{RawScore, Score};
use review_core::uci::collect;
use shakmaty::{uci::UciMove, Chess, Position, Role};
use std::collections::{BTreeMap, HashSet};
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
        e.send("uci");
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
    /// Raw result line for the cache: `bestmove|cp 31 e2e4 e7e5|mate -2 ...`.
    fn analyze(&mut self, game: &Game, ply: usize, depth: u32, multipv: u32) -> String {
        self.send("ucinewgame");
        self.send(&format!("setoption name MultiPV value {multipv}"));
        self.send(&format!("position fen {}", game.fen_at(ply)));
        self.send(&format!("go depth {depth}"));
        let r = collect(&self.wait("bestmove"));
        let mut out = r.bestmove.unwrap_or_else(|| "-".into());
        for l in &r.lines {
            let (k, v) = match l.score {
                RawScore::Cp(v) => ("cp", v),
                RawScore::Mate(v) => ("mate", v),
            };
            out.push_str(&format!("|{k} {v} {}", l.pv.join(" ")));
        }
        out
    }
}

/// One engine line from the cache, side-to-move relative.
#[derive(Clone, Debug)]
pub struct Line {
    pub score: RawScore,
    pub pv: Vec<String>,
}

fn decode_line(s: &str) -> Option<(Option<String>, Vec<Line>)> {
    let mut parts = s.split('|');
    let bm = parts.next()?;
    let bm = (bm != "-").then(|| bm.to_string());
    let lines = parts
        .filter_map(|p| {
            let mut it = p.split_whitespace();
            let kind = it.next()?;
            let v: i32 = it.next()?.parse().ok()?;
            let score = if kind == "cp" {
                RawScore::Cp(v)
            } else {
                RawScore::Mate(v)
            };
            Some(Line {
                score,
                pv: it.map(str::to_owned).collect(),
            })
        })
        .collect();
    Some((bm, lines))
}

struct Row {
    ply: usize,
    uci: String,
    class: String,
}

fn read_games(path: &str) -> BTreeMap<String, Vec<Row>> {
    let mut rdr = csv::Reader::from_path(path).expect("csv");
    let mut games: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    let swap = std::env::var("SWAP_MISS_BLUNDER").is_ok();
    for rec in rdr.records() {
        let r = rec.expect("row");
        games.entry(r[0].to_string()).or_default().push(Row {
            ply: r[1].parse().expect("ply"),
            uci: r[2].to_string(),
            class: match &r[3] {
                "miss" if swap => "blunder".into(),
                "blunder" if swap => "miss".into(),
                c => c.to_string(),
            },
        });
    }
    for rows in games.values_mut() {
        rows.sort_by_key(|r| r.ply);
    }
    games
}

/// Player ratings per game id from the CSV in `RATINGS` (`id,welo,belo,...`), if set.
fn ratings() -> &'static std::collections::HashMap<String, (String, String)> {
    static R: std::sync::OnceLock<std::collections::HashMap<String, (String, String)>> =
        std::sync::OnceLock::new();
    R.get_or_init(|| {
        let Ok(p) = std::env::var("RATINGS") else {
            return Default::default();
        };
        let mut r = csv::Reader::from_path(p).expect("ratings csv");
        r.records()
            .map(|x| {
                let x = x.unwrap();
                (x[0].to_string(), (x[1].to_string(), x[2].to_string()))
            })
            .collect()
    })
}

fn build(id: &str, rows: &[Row]) -> Option<Game> {
    let mut pos = Chess::default();
    let mut text = ratings().get(id).map_or(String::new(), |(w, b)| {
        format!("[WhiteElo \"{w}\"]\n[BlackElo \"{b}\"]\n\n")
    });
    for (i, r) in rows.iter().enumerate() {
        if r.ply != i + 1 {
            return None;
        }
        let mv = UciMove::from_ascii(r.uci.as_bytes())
            .ok()?
            .to_move(&pos)
            .ok()?;
        if i % 2 == 0 {
            text.push_str(&format!("{}. ", i / 2 + 1));
        }
        text.push_str(&shakmaty::san::San::from_move(&pos, mv).to_string());
        text.push(' ');
        pos.play_unchecked(mv);
    }
    text.push('*');
    parse(&text).ok()
}

fn value(r: Role) -> i32 {
    match r {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 0,
    }
}

/// Broad prefilter: after the move the opponent can capture one of our pieces (not a pawn)
/// worth more than what we just took. Every Brilliant candidate passes it.
fn maybe_offer(before: &Chess, after: &Chess, mv: &shakmaty::Move) -> bool {
    let gained = mv.capture().map(value).unwrap_or(0);
    after.legal_moves().iter().any(|m| {
        m.capture()
            .is_some_and(|t| t != Role::Pawn && t != Role::King && value(t) > gained)
    }) || before.legal_moves().len() <= 1
}

fn positions_needed(game: &Game) -> Vec<usize> {
    let mut need = HashSet::new();
    for (i, pm) in game.moves.iter().enumerate() {
        if maybe_offer(&game.positions[i], &game.positions[i + 1], &pm.mv) {
            need.insert(i);
            need.insert(i + 1);
        }
    }
    let mut v: Vec<_> = need.into_iter().collect();
    v.sort();
    v
}

fn analyze_cmd(csv_path: &str, cache: &str, depth: u32, threads: usize) {
    std::fs::create_dir_all(cache).expect("cache dir");
    let games = read_games(csv_path);
    let jobs: Vec<(String, Game)> = games
        .iter()
        .filter_map(|(id, rows)| Some((id.clone(), build(id, rows)?)))
        .collect();
    // ALL=1: every position (appending to what's cached), not just around possible Brilliants.
    let all = std::env::var("ALL").is_ok();
    let cache_s = cache.to_string();
    let todo = move |id: &str, g: &Game| -> Vec<usize> {
        let path = format!("{cache_s}/{id}.txt");
        let have: HashSet<usize> = std::fs::read_to_string(&path)
            .map(|t| {
                t.lines()
                    .filter_map(|l| l.split('\t').next()?.parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        if !all && std::path::Path::new(&path).exists() {
            return vec![];
        }
        let want = if all {
            (0..g.positions.len()).collect()
        } else {
            positions_needed(g)
        };
        want.into_iter()
            .filter(|p| !have.contains(p) && terminal_eval(&g.positions[*p]).is_none())
            .collect()
    };
    let jobs: Vec<(String, Game, Vec<usize>)> = jobs
        .into_iter()
        .map(|(id, g)| {
            let need = todo(&id, &g);
            (id, g, need)
        })
        .filter(|j| !j.2.is_empty())
        .collect();
    let total: usize = jobs.iter().map(|j| j.2.len()).sum();
    eprintln!("{} games, {total} positions to analyse", jobs.len());
    let queue = Arc::new(Mutex::new(jobs));
    let done = Arc::new(Mutex::new(0usize));
    let start = std::time::Instant::now();
    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let (queue, cache, done) = (queue.clone(), cache.to_string(), done.clone());
            std::thread::spawn(move || {
                let mut eng = Engine::start();
                loop {
                    let Some((id, game, need)) = queue.lock().unwrap().pop() else {
                        return;
                    };
                    let mut out = String::new();
                    for &p in &need {
                        out.push_str(&format!("{p}\t{}\n", eng.analyze(&game, p, depth, 3)));
                    }
                    let path = format!("{cache}/{id}.txt");
                    let old = std::fs::read_to_string(&path).unwrap_or_default();
                    std::fs::write(&path, old + &out).expect("write");
                    let mut d = done.lock().unwrap();
                    *d += need.len();
                    let secs = start.elapsed().as_secs_f64();
                    eprintln!(
                        "{}/{total} positions, {:.0} s, eta {:.0} min",
                        *d,
                        secs,
                        secs / *d as f64 * (total - *d) as f64 / 60.0
                    );
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
}

/// Cached analysis of one game: per position, (bestmove, lines).
pub type Lines = Vec<Option<(Option<String>, Vec<Line>)>>;

fn load(cache: &str, id: &str, game: &Game) -> Option<Lines> {
    let text = std::fs::read_to_string(format!("{cache}/{id}.txt")).ok()?;
    let mut v: Lines = vec![None; game.positions.len()];
    for l in text.lines() {
        let (p, rest) = l.split_once('\t')?;
        v[p.parse::<usize>().ok()?] = decode_line(rest);
    }
    Some(v)
}

/// `load`, with positions re-searched by the `deep` command (dir in `DEEP`) taking over.
fn load_all(cache: &str, id: &str, game: &Game) -> Option<Lines> {
    let mut lines = load(cache, id, game)?;
    if let Some(d) = std::env::var("DEEP")
        .ok()
        .and_then(|deep| load(&deep, id, game))
    {
        for (p, l) in d.into_iter().enumerate() {
            if l.is_some() {
                lines[p] = l;
            }
        }
    }
    Some(lines)
}

fn to_evals(game: &Game, lines: &Lines) -> Vec<Option<PosEval>> {
    (0..game.positions.len())
        .map(|p| {
            if let Some(t) = game_eval(game, p) {
                return Some(t);
            }
            let (bm, ls) = lines[p].as_ref()?;
            let turn = game.positions[p].turn();
            let first = ls.first()?;
            Some(PosEval {
                score: Score::from_uci(first.score, turn),
                best: bm.clone().or_else(|| first.pv.first().cloned()),
                second: ls.get(1).map(|l| Score::from_uci(l.score, turn)),
            })
        })
        .collect()
}

#[derive(Default)]
struct Tally {
    labelled: usize,
    hits: usize,
    false_pos: usize,
}

fn score_cmd(csv_path: &str, cache: &str, test_ids: Option<&str>) {
    let games = read_games(csv_path);
    let test: HashSet<String> = test_ids
        .map(|p| {
            let mut r = csv::Reader::from_path(p).expect("test csv");
            r.records().map(|x| x.unwrap()[0].to_string()).collect()
        })
        .unwrap_or_default();
    let (mut dev, mut tst) = (Tally::default(), Tally::default());
    let mut misses = Vec::new();
    let mut fps = Vec::new();
    for (id, rows) in &games {
        let Some(game) = build(id, rows) else {
            continue;
        };
        let Some(lines) = load_all(cache, id, &game) else {
            continue;
        };
        let evals = to_evals(&game, &lines);
        let r = review(&game, &evals);
        let t = if test.contains(id) {
            &mut tst
        } else {
            &mut dev
        };
        for (i, row) in rows.iter().enumerate() {
            if row.class == "skip" {
                continue;
            }
            let label = row.class == "brilliant";
            let ours = r.moves[i]
                .as_ref()
                .is_some_and(|m| m.class == Class::Brilliant);
            t.labelled += label as usize;
            t.hits += (label && ours) as usize;
            if ours && !label {
                t.false_pos += 1;
                fps.push(format!("{id} {} {} ({})", row.ply, row.uci, row.class));
            }
            if label && !ours {
                let got = r.moves[i].as_ref().map_or("-", |m| m.class.name());
                misses.push(format!("{id} {} {} (ours {got})", row.ply, row.uci));
            }
        }
    }
    let show = |name: &str, t: &Tally| {
        eprintln!(
            "{name}: {}/{} found ({:.1}%), {} false positives",
            t.hits,
            t.labelled,
            100.0 * t.hits as f64 / t.labelled.max(1) as f64,
            t.false_pos
        )
    };
    show("dev ", &dev);
    show("test", &tst);
    let dump = |name: &str, v: &[String]| {
        let _ = std::fs::write(format!("{cache}/../{name}.txt"), v.join("\n"));
    };
    dump("misses", &misses);
    dump("false_positives", &fps);
}

/// Mover's material lead after playing `pv` from `pos` (stops at the first illegal move).
fn lead_after(pos: &Chess, pv: &[String], plies: usize, mover: shakmaty::Color) -> i32 {
    let mut p = pos.clone();
    for u in pv.iter().take(plies) {
        let Some(m) = UciMove::from_ascii(u.as_bytes())
            .ok()
            .and_then(|m| m.to_move(&p).ok())
        else {
            break;
        };
        p.play_unchecked(m);
    }
    br::material(&p, mover) - br::material(&p, !mover)
}

fn cp_of(s: RawScore) -> i32 {
    match s {
        RawScore::Cp(v) => v,
        RawScore::Mate(n) if n > 0 => 10000 - 10 * n,
        RawScore::Mate(n) => -10000 - 10 * n,
    }
}

/// One CSV row per move that leaves an offer, plus every labelled Brilliant.
fn features_cmd(csv_path: &str, cache: &str, out: &str, test_ids: Option<&str>) {
    let games = read_games(csv_path);
    let test: HashSet<String> = test_ids
        .map(|p| {
            let mut r = csv::Reader::from_path(p).expect("test csv");
            r.records().map(|x| x.unwrap()[0].to_string()).collect()
        })
        .unwrap_or_default();
    let mut w = csv::Writer::from_path(out).expect("out");
    w.write_record(
        [
            "id",
            "ply",
            "test",
            "label",
            "ours",
            "book",
            "offer",
            "in_check",
            "promo",
            "n_legal",
            "gain",
            "captured",
            "moved",
            "regain",
            "mate_acc",
            "threat",
            "stale",
            "lead",
            "rank",
            "cp_best",
            "cp_second",
            "cp_third",
            "cp_played",
            "cp_after",
            "lead_pv4",
            "lead_pv8",
            "lead_reply6",
            "lead_reply12",
            "model",
        ]
        .into_iter()
        .chain(br::NAMES),
    )
    .unwrap();
    for (id, rows) in &games {
        let Some(game) = build(id, rows) else {
            continue;
        };
        let Some(lines) = load_all(cache, id, &game) else {
            continue;
        };
        let evals = to_evals(&game, &lines);
        let r = review(&game, &evals);
        for (i, row) in rows.iter().enumerate() {
            let (before, after) = (&game.positions[i], &game.positions[i + 1]);
            let mv = &game.moves[i].mv;
            let label = row.class == "brilliant";
            let off = br::offer(mv, after);
            if off.is_none() && !label {
                continue;
            }
            let Some((_, ls)) = lines[i].as_ref() else {
                continue;
            };
            let mover = before.turn();
            let ours = r.moves[i].as_ref().map_or("-", |m| m.class.name());
            let rank = ls
                .iter()
                .position(|l| l.pv.first() == Some(&row.uci))
                .map_or(0, |k| k + 1);
            let cp = |k: usize| {
                ls.get(k)
                    .map_or(String::new(), |l| cp_of(l.score).to_string())
            };
            // Eval after the move, mover's point of view.
            let after_cp = evals[i + 1].as_ref().map(|e| match e.score {
                Score::Cp(c) => {
                    if mover == shakmaty::Color::White {
                        c
                    } else {
                        -c
                    }
                }
                Score::Mate { white_wins, moves } => {
                    let v = 10000 - 10 * moves as i32;
                    if white_wins == (mover == shakmaty::Color::White) {
                        v
                    } else {
                        -v
                    }
                }
            });
            let played_cp = if rank > 0 {
                cp_of(ls[rank - 1].score).to_string()
            } else {
                after_cp.map_or(String::new(), |c| c.to_string())
            };
            let lead = br::material(before, mover) - br::material(before, !mover);
            let pv_line = if rank > 0 {
                ls[rank - 1].pv.clone()
            } else {
                vec![]
            };
            let reply = lines[i + 1]
                .as_ref()
                .and_then(|(_, l)| l.first())
                .map(|l| l.pv.clone())
                .unwrap_or_default();
            let stale = off.as_ref().is_some_and(|o| {
                !o.moved_piece
                    && i >= 2
                    && game.positions[i - 1].board().piece_at(o.square)
                        == after.board().piece_at(o.square)
                    && game.positions[i - 1]
                        .legal_moves()
                        .iter()
                        .any(|m| m.to() == o.square && br::see(&game.positions[i - 1], m) >= 2)
            });
            let o = off.clone();
            let f = |x: Option<i32>| x.map_or(String::new(), |v| v.to_string());
            w.write_record(
                [
                    id.clone(),
                    row.ply.to_string(),
                    (test.contains(id) as u8).to_string(),
                    row.class.clone(),
                    ours.to_string(),
                    (row.class == "book").to_string(),
                    (o.is_some() as u8).to_string(),
                    (before.is_check() as u8).to_string(),
                    (mv.promotion().is_some() as u8).to_string(),
                    before.legal_moves().len().to_string(),
                    f(o.as_ref().map(|o| o.gain)),
                    f(o.as_ref().map(|o| o.captured)),
                    f(o.as_ref().map(|o| o.moved_piece as i32)),
                    f(o.as_ref().map(|o| o.regain)),
                    f(o.as_ref().map(|o| o.mate_after_accept as i32)),
                    f(o.as_ref().map(|o| o.threat)),
                    (stale as u8).to_string(),
                    lead.to_string(),
                    rank.to_string(),
                    cp(0),
                    cp(1),
                    cp(2),
                    played_cp,
                    f(after_cp),
                    if rank > 0 {
                        (lead_after(before, &pv_line, 4, mover) - lead).to_string()
                    } else {
                        String::new()
                    },
                    if rank > 0 {
                        (lead_after(before, &pv_line, 8, mover) - lead).to_string()
                    } else {
                        String::new()
                    },
                    (lead_after(after, &reply, 6, mover) - lead).to_string(),
                    (lead_after(after, &reply, 12, mover) - lead).to_string(),
                ]
                .into_iter()
                .chain({
                    let f = match (&evals[i], &evals[i + 1]) {
                        (Some(b), Some(a)) => br::features(&game.positions, i, mv, &row.uci, b, a),
                        _ => None,
                    };
                    std::iter::once(if f.is_some() {
                        "1".to_string()
                    } else {
                        "0".to_string()
                    })
                    .chain(
                        f.map_or([0.0; br::N], |f| f.vector())
                            .map(|x| x.to_string()),
                    )
                }),
            )
            .unwrap();
        }
    }
}

/// Re-search, deeper, the positions around plausible Brilliants (an offer, not much lost).
fn deep_cmd(csv_path: &str, cache: &str, deep: &str, depth: u32, threads: usize) {
    std::fs::create_dir_all(deep).expect("deep dir");
    let games = read_games(csv_path);
    let mut jobs = Vec::new();
    for (id, rows) in &games {
        if std::path::Path::new(&format!("{deep}/{id}.txt")).exists() {
            continue;
        }
        let Some(game) = build(id, rows) else {
            continue;
        };
        let Some(lines) = load_all(cache, id, &game) else {
            continue;
        };
        let evals = to_evals(&game, &lines);
        let mut need = std::collections::BTreeSet::new();
        for i in 0..game.moves.len() {
            let (before, after) = (&game.positions[i], &game.positions[i + 1]);
            let mv = &game.moves[i].mv;
            if before.is_check() || mv.promotion().is_some() || br::offer(mv, after).is_none() {
                continue;
            }
            let (Some(b), Some(a)) = (&evals[i], &evals[i + 1]) else {
                continue;
            };
            let c = before.turn();
            let loss = b.score.win_pct_for(c) - a.score.win_pct_for(c);
            if loss <= 10.0 && a.score.win_pct_for(c) >= 40.0 {
                need.insert(i);
                need.insert(i + 1);
            }
        }
        if !need.is_empty() {
            jobs.push((id.clone(), game, need.into_iter().collect::<Vec<_>>()));
        }
    }
    let total: usize = jobs.iter().map(|j| j.2.len()).sum();
    eprintln!("{} games, {total} positions at depth {depth}", jobs.len());
    let queue = Arc::new(Mutex::new(jobs));
    let done = Arc::new(Mutex::new(0usize));
    let start = std::time::Instant::now();
    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let (queue, deep, done) = (queue.clone(), deep.to_string(), done.clone());
            std::thread::spawn(move || {
                let mut eng = Engine::start();
                loop {
                    let Some((id, game, need)) = queue.lock().unwrap().pop() else {
                        return;
                    };
                    let mut out = String::new();
                    for &p in &need {
                        if terminal_eval(&game.positions[p]).is_some() {
                            continue;
                        }
                        out.push_str(&format!("{p}\t{}\n", eng.analyze(&game, p, depth, 3)));
                    }
                    std::fs::write(format!("{deep}/{id}.txt"), out).expect("write");
                    let mut d = done.lock().unwrap();
                    *d += need.len();
                    let secs = start.elapsed().as_secs_f64();
                    eprintln!(
                        "{}/{total}, eta {:.0} min",
                        *d,
                        secs / *d as f64 * (total - *d) as f64 / 60.0
                    );
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
}

/// Labelled games as JSON (`[{id, color: "w"|"b", rated, expected: [[move_no, san]], pgn}]`)
/// to the moves CSV. Only the labelled player's moves in rated games are scored; the rest
/// are written as `skip`.
fn convert_cmd(json: &str, out: &str) {
    let games: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(json).expect("json")).expect("parse");
    let mut w = csv::Writer::from_path(out).expect("out");
    w.write_record(["game_id", "ply", "uci", "chesscom_class"])
        .unwrap();
    for g in &games {
        let Ok(game) = parse(g["pgn"].as_str().unwrap_or("")) else {
            continue;
        };
        let white = g["color"] == "w";
        let rated = g["rated"].as_bool().unwrap_or(false);
        let moves_at = |k: &str| -> Vec<(u64, String)> {
            g[k].as_array()
                .map(|a| {
                    a.iter()
                        .map(|e| {
                            (
                                e[0].as_str().unwrap().parse().unwrap(),
                                e[1].as_str()
                                    .unwrap()
                                    .trim_end_matches(['+', '#'])
                                    .to_string(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let expected = moves_at("expected");
        let negatives = moves_at("negatives");
        for (i, m) in game.moves.iter().enumerate() {
            let mine = (i % 2 == 0) == white;
            let no = (i / 2 + 1) as u64;
            let san = m.san.trim_end_matches(['+', '#']);
            let full = g["labels"]
                .as_object()
                .and_then(|l| l.get(&(i + 1).to_string()))
                .and_then(|v| v.as_str());
            let class = if let Some(c) = full {
                c
            } else if g["labels"].is_object() {
                "skip"
            } else if mine && expected.iter().any(|(n, s)| *n == no && s == san) {
                "brilliant"
            } else if mine && (rated || negatives.iter().any(|(n, s)| *n == no && s == san)) {
                "none"
            } else {
                "skip"
            };
            w.write_record([
                g["id"].as_str().unwrap(),
                &(i + 1).to_string(),
                &m.uci,
                class,
            ])
            .unwrap();
        }
    }
}

/// Every move with both labels and the grading inputs (mover's view), for tuning all classes.
fn classes_cmd(csv_path: &str, cache: &str, out: &str, test_ids: Option<&str>) {
    let games = read_games(csv_path);
    let test: HashSet<String> = test_ids
        .map(|p| {
            let mut r = csv::Reader::from_path(p).expect("test csv");
            r.records().map(|x| x.unwrap()[0].to_string()).collect()
        })
        .unwrap_or_default();
    let mut w = csv::Writer::from_path(out).expect("out");
    w.write_record([
        "id",
        "ply",
        "test",
        "label",
        "ours",
        "prev_label",
        "best",
        "cp_best",
        "cp_second",
        "cp_after",
        "n_legal",
        "in_check",
        "capture",
        "recapture",
        "gives_check",
        "lead",
        "cp_prev",
        "elo",
    ])
    .unwrap();
    let pov = |s: Score, c: shakmaty::Color| match s {
        Score::Cp(v) => {
            if c == shakmaty::Color::White {
                v
            } else {
                -v
            }
        }
        Score::Mate { white_wins, moves } => {
            let v = 10000 - 10 * moves as i32;
            if white_wins == (c == shakmaty::Color::White) {
                v
            } else {
                -v
            }
        }
    };
    for (id, rows) in &games {
        let Some(game) = build(id, rows) else {
            continue;
        };
        let Some(lines) = load_all(cache, id, &game) else {
            continue;
        };
        let evals = to_evals(&game, &lines);
        let r = review(&game, &evals);
        for (i, row) in rows.iter().enumerate() {
            let (Some(b), Some(a)) = (&evals[i], &evals[i + 1]) else {
                continue;
            };
            let pos = &game.positions[i];
            let c = pos.turn();
            let mv = &game.moves[i].mv;
            let recapture = i > 0
                && game.moves[i - 1].mv.is_capture()
                && mv.is_capture()
                && game.moves[i - 1].mv.to() == mv.to();
            w.write_record([
                id.clone(),
                row.ply.to_string(),
                (test.contains(id) as u8).to_string(),
                row.class.clone(),
                r.moves[i]
                    .as_ref()
                    .map_or("-", |m| m.class.name())
                    .to_lowercase(),
                if i > 0 {
                    rows[i - 1].class.clone()
                } else {
                    String::new()
                },
                ((b.best.as_deref() == Some(row.uci.as_str())) as u8).to_string(),
                pov(b.score, c).to_string(),
                b.second.map_or(String::new(), |s| pov(s, c).to_string()),
                pov(a.score, c).to_string(),
                pos.legal_moves().len().to_string(),
                (pos.is_check() as u8).to_string(),
                (mv.is_capture() as u8).to_string(),
                (recapture as u8).to_string(),
                (game.positions[i + 1].is_check() as u8).to_string(),
                (br::material(pos, c) - br::material(pos, !c)).to_string(),
                if i > 0 {
                    evals[i - 1]
                        .as_ref()
                        .map_or(String::new(), |e| pov(e.score, c).to_string())
                } else {
                    String::new()
                },
                game.header(if c == shakmaty::Color::White {
                    "WhiteElo"
                } else {
                    "BlackElo"
                })
                .unwrap_or("")
                .to_string(),
            ])
            .unwrap();
        }
    }
}

/// Book labels if positions seen `n`+ times in master games (`book_stats` output) also count
/// as book, against chess.com's Book labels.
fn book_cmd(csv_path: &str, counts: &str, test_ids: Option<&str>) {
    use shakmaty::{zobrist::Zobrist64, EnPassantMode};
    let counts: std::collections::HashMap<u64, u32> = std::fs::read_to_string(counts)
        .expect("counts")
        .lines()
        .filter_map(|l| {
            let (k, c) = l.split_once('\t')?;
            Some((k.parse().ok()?, c.parse().ok()?))
        })
        .collect();
    let test: HashSet<String> = test_ids
        .map(|p| {
            let mut r = csv::Reader::from_path(p).expect("test csv");
            r.records().map(|x| x.unwrap()[0].to_string()).collect()
        })
        .unwrap_or_default();
    let games: Vec<(bool, Game, Vec<bool>)> = read_games(csv_path)
        .iter()
        .filter_map(|(id, rows)| {
            let g = build(id, rows)?;
            Some((
                test.contains(id),
                g,
                rows.iter().map(|r| r.class == "book").collect(),
            ))
        })
        .collect();
    let book = review_core::book::Book::get();
    for n in [0u32, 2, 3, 4, 5, 6, 8, 10, 15, 20, 30, 50, 100, 1_000_000] {
        let mut t = [[0usize; 4]; 2]; // per split: tp, fp, fn, total moves
        for (is_test, g, labels) in &games {
            let mut in_book = true;
            for (i, &label) in labels.iter().enumerate() {
                let p = &g.positions[i + 1];
                let k = p.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0;
                // NAMED_MIN=m: a named-line position only counts if masters reached it m+ times.
                let named_min: u32 = std::env::var("NAMED_MIN")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let c = counts.get(&k).copied().unwrap_or(0);
                in_book = in_book && ((book.on_line(p) && c >= named_min) || (n > 0 && c >= n));
                let s = &mut t[*is_test as usize];
                s[0] += (in_book && label) as usize;
                s[1] += (in_book && !label) as usize;
                s[2] += (!in_book && label) as usize;
                s[3] += 1;
            }
        }
        let f = |s: [usize; 4]| {
            format!(
                "tp {} fp {} fn {} -> wrong {}",
                s[0],
                s[1],
                s[2],
                s[1] + s[2]
            )
        };
        eprintln!("n {n:>7}: dev {} | test {}", f(t[0]), f(t[1]));
    }
}

/// Time `review()` over every cached game (the work the review page redoes as evals arrive).
fn time_cmd(csv_path: &str, cache: &str) {
    let games = read_games(csv_path);
    let mut set = Vec::new();
    for (id, rows) in &games {
        let Some(game) = build(id, rows) else {
            continue;
        };
        let Some(lines) = load_all(cache, id, &game) else {
            continue;
        };
        let evals = to_evals(&game, &lines);
        set.push((game, evals));
    }
    let plies: usize = set.iter().map(|(g, _)| g.moves.len()).sum();
    let reps = 5;
    let start = std::time::Instant::now();
    for _ in 0..reps {
        for (g, e) in &set {
            std::hint::black_box(review(g, e));
        }
    }
    let per = start.elapsed() / reps;
    eprintln!(
        "review(): {} games, {plies} plies, {per:?} per pass, {:.1} µs per ply",
        set.len(),
        per.as_secs_f64() * 1e6 / plies as f64
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("analyze") => analyze_cmd(
            &args[1],
            &args[2],
            args.get(3).map_or(14, |d| d.parse().unwrap()),
            args.get(4).map_or(4, |t| t.parse().unwrap()),
        ),
        Some("deep") => deep_cmd(
            &args[1],
            &args[2],
            &args[3],
            args[4].parse().unwrap(),
            args[5].parse().unwrap(),
        ),
        Some("features") => features_cmd(
            &args[1],
            &args[2],
            &args[3],
            args.get(4).map(String::as_str),
        ),
        Some("convert") => convert_cmd(&args[1], &args[2]),
        Some("classes") => classes_cmd(
            &args[1],
            &args[2],
            &args[3],
            args.get(4).map(String::as_str),
        ),
        Some("book") => book_cmd(&args[1], &args[2], args.get(3).map(String::as_str)),
        Some("score") => score_cmd(&args[1], &args[2], args.get(3).map(String::as_str)),
        Some("time") => time_cmd(&args[1], &args[2]),
        _ => eprintln!(
            "usage: brilliant_bench <mode> ...\n\
             \x20 analyze  moves.csv cache/ [depth] [threads]\n\
             \x20 deep     moves.csv cache/ deep/ depth threads\n\
             \x20 score    moves.csv cache/ [test-ids.csv]\n\
             \x20 features moves.csv cache/ out.csv [test-ids.csv]\n\
             \x20 classes  moves.csv cache/ out.csv [test-ids.csv]\n\
             \x20 book     moves.csv counts.tsv [test-ids.csv]\n\
             \x20 convert  games.json moves.csv\n\
             \x20 time     moves.csv cache/"
        ),
    }
}
