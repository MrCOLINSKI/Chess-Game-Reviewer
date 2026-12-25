//! Extends every line of `core/data/openings.txt` past its named moves.
//!
//! `cargo run -p tools --release --bin deepen_openings -- BOOK.bin [BOOK.bin…]`
//! from the repo root, with `stockfish` on PATH (or `STOCKFISH=/path`).
//!
//! For each line: follow the most played move of the first Polyglot book that knows the
//! position, while Stockfish rates it within `MAX_LOSS_CP` of its best and it doesn't undo
//! the side's previous move, up to `BOOK_PLIES`; then Stockfish's own moves until the line
//! has `MIN_PLIES`. The book and engine moves become columns 4 and 5.
use review_core::pgn::{replay, san_tokens};
use shakmaty::san::San;
use shakmaty::uci::UciMove;
use shakmaty::zobrist::Zobrist64;
use shakmaty::{CastlingMode, Chess, EnPassantMode, File, Move, Position, Rank, Role, Square};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const BOOK_PLIES: usize = 60;
const MIN_PLIES: usize = 40;
const MAX_LOSS_CP: i32 = 60;
const CHECK_NODES: u32 = 40_000;
const FILL_DEPTH: u32 = 12;
const DATA: &str = "core/data/openings.txt";

/// A Polyglot book: position key -> (raw move, weight).
struct Book(HashMap<u64, Vec<(u16, u16)>>);

impl Book {
    fn load(path: &str) -> std::io::Result<Book> {
        let bytes = std::fs::read(path)?;
        let mut map: HashMap<u64, Vec<(u16, u16)>> = HashMap::new();
        for e in bytes.as_chunks::<16>().0 {
            let key = u64::from_be_bytes(e[0..8].try_into().unwrap());
            let mv = u16::from_be_bytes([e[8], e[9]]);
            let weight = u16::from_be_bytes([e[10], e[11]]);
            map.entry(key).or_default().push((mv, weight));
        }
        Ok(Book(map))
    }

    /// The book's most played legal move here.
    fn best(&self, pos: &Chess) -> Option<Move> {
        self.0
            .get(&pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0)?
            .iter()
            .filter_map(|&(raw, w)| Some((decode(pos, raw)?, w)))
            .max_by_key(|&(_, w)| w)
            .map(|(m, _)| m)
    }
}

/// Polyglot move bits: to file, to rank, from file, from rank, promotion. Castling is
/// written as the king taking its own rook (e1h1).
fn decode(pos: &Chess, raw: u16) -> Option<Move> {
    let sq = |f: u16, r: u16| Square::from_coords(File::new(f as u32), Rank::new(r as u32));
    let to = sq(raw & 7, (raw >> 3) & 7);
    let from = sq((raw >> 6) & 7, (raw >> 9) & 7);
    let promotion = match (raw >> 12) & 7 {
        1 => Some(Role::Knight),
        2 => Some(Role::Bishop),
        3 => Some(Role::Rook),
        4 => Some(Role::Queen),
        _ => None,
    };
    UciMove::Normal {
        from,
        to,
        promotion,
    }
    .to_move(pos)
    .ok()
    .or_else(|| {
        pos.legal_moves()
            .iter()
            .find(|m| m.is_castle() && m.from() == Some(from) && m.to() == to)
            .copied()
    })
}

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
        e.wait("uciok");
        e.send("setoption name Threads value 1");
        e.send("setoption name Hash value 32");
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
    fn position(&mut self, moves: &[String]) {
        self.send(&format!("position startpos moves {}", moves.join(" ")));
    }
    /// Score (centipawns, side to move) of a search, optionally restricted to one move.
    fn score(&mut self, moves: &[String], only: Option<&str>) -> i32 {
        self.position(moves);
        let restrict = only
            .map(|m| format!(" searchmoves {m}"))
            .unwrap_or_default();
        self.send(&format!("go nodes {CHECK_NODES}{restrict}"));
        let out = self.wait("bestmove");
        out.iter()
            .rev()
            .find_map(|l| review_core::uci::parse_info(l))
            .map(|i| match i.score {
                review_core::score::RawScore::Cp(c) => c,
                review_core::score::RawScore::Mate(n) if n > 0 => 10_000 - n,
                review_core::score::RawScore::Mate(n) => -10_000 - n,
            })
            .unwrap_or(0)
    }
    fn best(&mut self, moves: &[String]) -> Option<String> {
        self.position(moves);
        self.send(&format!("go depth {FILL_DEPTH}"));
        let out = self.wait("bestmove");
        review_core::uci::collect(&out).bestmove
    }
}

fn uci_of(m: &Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}

/// Draw by repetition or the fifty-move rule is near enough to stop a line.
fn finished(pos: &Chess, seen: &[u64]) -> bool {
    let key = pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0;
    pos.is_game_over() || pos.halfmoves() >= 100 || seen.iter().filter(|&&k| k == key).count() >= 2
}

fn deepen(books: &[Book], eng: &mut Engine, named: &[String]) -> (Vec<String>, Vec<String>) {
    let Ok((positions, played)) = replay(Chess::default(), CastlingMode::Standard, named) else {
        return (Vec::new(), Vec::new());
    };
    let mut pos = positions.last().unwrap().clone();
    let mut seen: Vec<u64> = positions
        .iter()
        .map(|p| p.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0)
        .collect();
    let mut ucis: Vec<String> = played.iter().map(|p| uci_of(&p.mv)).collect();
    let mut last: Vec<Move> = played.iter().map(|p| p.mv).collect();
    let (mut book, mut engine) = (Vec::new(), Vec::new());
    let push = |pos: &mut Chess,
                m: Move,
                out: &mut Vec<String>,
                ucis: &mut Vec<String>,
                last: &mut Vec<Move>,
                seen: &mut Vec<u64>| {
        out.push(San::from_move(pos, m).to_string());
        ucis.push(uci_of(&m));
        last.push(m);
        pos.play_unchecked(m);
        seen.push(pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0);
    };
    while ucis.len() < BOOK_PLIES && !finished(&pos, &seen) {
        let Some(m) = books.iter().find_map(|b| b.best(&pos)) else {
            break;
        };
        // Undoing the side's last move: book noise, not theory.
        if let Some(p) = last.len().checked_sub(2).map(|i| last[i]) {
            if p.to() == m.from().unwrap_or(m.to()) && p.from() == Some(m.to()) {
                break;
            }
        }
        let best = eng.score(&ucis, None);
        let mine = eng.score(&ucis, Some(&uci_of(&m)));
        if mine < best - MAX_LOSS_CP {
            break;
        }
        push(&mut pos, m, &mut book, &mut ucis, &mut last, &mut seen);
    }
    while ucis.len() < MIN_PLIES && !finished(&pos, &seen) {
        let Some(m) = eng
            .best(&ucis)
            .and_then(|u| u.parse::<UciMove>().ok())
            .and_then(|u| u.to_move(&pos).ok())
        else {
            break;
        };
        push(&mut pos, m, &mut engine, &mut ucis, &mut last, &mut seen);
    }
    (book, engine)
}

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    assert!(
        !paths.is_empty(),
        "usage: deepen_openings BOOK.bin [BOOK.bin…]"
    );
    let books: Vec<Book> = paths.iter().map(|p| Book::load(p).expect(p)).collect();
    let text = std::fs::read_to_string(DATA).expect(DATA);
    let rows: Vec<Vec<String>> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split('\t').map(str::to_string).collect())
        .collect();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let mut out: Vec<Option<String>> = vec![None; rows.len()];
    let results = std::sync::Mutex::new(&mut out);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let mut eng = Engine::start();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(r) = rows.get(i) else { break };
                    let (book, engine) = deepen(&books, &mut eng, &san_tokens(&r[2]));
                    let line = format!(
                        "{}\t{}\t{}\t{}\t{}\t{}",
                        r[0],
                        r[1],
                        r[2],
                        book.join(" "),
                        engine.join(" "),
                        // How often it is played, from `line_counts`.
                        r.get(5).map_or("", String::as_str)
                    );
                    results.lock().unwrap()[i] = Some(line);
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if d.is_multiple_of(200) {
                        eprintln!("{d}/{}", rows.len());
                    }
                }
            });
        }
    });
    let body: Vec<String> = out.into_iter().map(Option::unwrap).collect();
    std::fs::write(DATA, body.join("\n") + "\n").expect(DATA);
    eprintln!("wrote {} lines to {DATA}", body.len());
}
