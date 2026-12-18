//! Counts opening positions in master games (not part of the site).
//!
//! Input: Lichess broadcast PGN dumps (`lichess_db_broadcast_*.pgn.zst`, CC0). For every game
//! where both players are rated `min_elo`+, each position in the first `plies` half-moves is
//! counted once. Output: `zobrist<TAB>count` for positions seen at least twice; or, when
//! `MIN_GAMES` is set, the master book for `core/data/master_book.txt`: every line the games
//! follow from the start while each position was seen in `MIN_GAMES`+ games, as a move tree
//! (each node is its SAN, then its children, then `)`). With `MASTER_BIN=n` (and `RARE_BELOW=m`) instead: the
//! binary `core/data/master_book.bin` (see `book::encode_master`) of positions reached from
//! the start through positions seen in `n`+ games, leaving out those the named book has,
//! plus the named-line positions seen in fewer than `m` games.
//!
//! `cargo run -p tools --release --bin book_stats -- out min_elo plies FILE.pgn.zst…`
use review_core::pgn::san_tokens;
use shakmaty::{san::San, zobrist::Zobrist64, Chess, EnPassantMode, Position};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};

#[derive(Default)]
struct Node {
    children: std::collections::BTreeMap<String, Node>,
}

impl Node {
    fn write(&self, out: &mut String) {
        for (san, child) in &self.children {
            out.push_str(san);
            out.push(' ');
            child.write(out);
            out.push_str(") ");
        }
    }
    fn size(&self) -> usize {
        1 + self.children.values().map(Node::size).sum::<usize>()
    }
}

fn elo(line: &str) -> Option<u32> {
    line.split('"').nth(1)?.parse().ok()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = &args[0];
    let min_elo: u32 = args[1].parse().expect("min_elo");
    let plies: usize = args[2].parse().expect("plies");
    let mut counts: HashMap<u64, u32> = HashMap::new();
    let mut kept: Vec<Vec<String>> = Vec::new();
    let (mut games, mut used) = (0usize, 0usize);
    for path in &args[3..] {
        let f = std::fs::File::open(path).expect("open");
        let r = BufReader::new(zstd::Decoder::new(f).expect("zstd"));
        let (mut we, mut be, mut variant, mut fen) = (None, None, false, false);
        let mut text = String::new();
        let mut in_moves = false;
        let mut flush = |text: &mut String, we: Option<u32>, be: Option<u32>, skip: bool| {
            games += 1;
            if !skip && we.is_some_and(|e| e >= min_elo) && be.is_some_and(|e| e >= min_elo) {
                used += 1;
                let mut pos = Chess::default();
                let mut seen = HashSet::new();
                let mut sans = Vec::new();
                for tok in san_tokens(text).iter().take(plies) {
                    let Some(m) = San::from_ascii(tok.as_bytes())
                        .ok()
                        .and_then(|s| s.to_move(&pos).ok())
                    else {
                        break;
                    };
                    sans.push(San::from_move(&pos, m).to_string());
                    pos.play_unchecked(m);
                    let k = pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0;
                    if seen.insert(k) {
                        *counts.entry(k).or_default() += 1;
                    }
                }
                kept.push(sans);
            }
            text.clear();
        };
        for line in r.lines() {
            let line = line.expect("read");
            if line.starts_with('[') {
                if in_moves {
                    flush(&mut text, we, be, variant || fen);
                    (we, be, variant, fen) = (None, None, false, false);
                    in_moves = false;
                }
                if line.starts_with("[WhiteElo ") {
                    we = elo(&line);
                } else if line.starts_with("[BlackElo ") {
                    be = elo(&line);
                } else if line.starts_with("[Variant ") && !line.contains("Standard") {
                    variant = true;
                } else if line.starts_with("[FEN ") {
                    fen = true;
                }
            } else if !line.trim().is_empty() {
                in_moves = true;
                text.push_str(&line);
                text.push(' ');
            }
        }
        if in_moves {
            flush(&mut text, we, be, variant || fen);
        }
        eprintln!(
            "{path}: {games} games, {used} used, {} positions",
            counts.len()
        );
    }
    if let Some(min) = std::env::var("MASTER_BIN")
        .ok()
        .and_then(|m| m.parse::<u32>().ok())
    {
        // Positions seen in `min`+ games that the named book doesn't already have.
        let book = review_core::book::Book::get();
        let mut tops: Vec<u32> = Vec::new();
        for sans in &kept {
            let mut pos = Chess::default();
            for san in sans {
                let m = San::from_ascii(san.as_bytes())
                    .unwrap()
                    .to_move(&pos)
                    .unwrap();
                pos.play_unchecked(m);
                let k = pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0;
                if counts.get(&k).copied().unwrap_or(0) < min {
                    break;
                }
                if !book.on_line(&pos) {
                    tops.push((k >> 32) as u32);
                }
            }
        }
        // Named-line positions masters reached fewer than RARE_BELOW times.
        let rare_below: u32 = std::env::var("RARE_BELOW")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let rare: Vec<u32> = book
            .line_keys()
            .filter(|k| counts.get(k).copied().unwrap_or(0) < rare_below)
            .map(|k| (k >> 32) as u32)
            .collect();
        eprintln!("{} extra, {} rare", tops.len(), rare.len());
        let bytes = review_core::book::encode_master(tops, rare);
        std::fs::write(out, &bytes).expect("write");
        eprintln!("{} bytes", bytes.len());
        return;
    }
    let mut w = std::io::BufWriter::new(std::fs::File::create(out).expect("out"));
    if let Some(min) = std::env::var("MIN_GAMES")
        .ok()
        .and_then(|m| m.parse::<u32>().ok())
    {
        let mut tree = Node::default();
        for sans in &kept {
            let mut pos = Chess::default();
            let mut node = &mut tree;
            for san in sans {
                let m = San::from_ascii(san.as_bytes())
                    .unwrap()
                    .to_move(&pos)
                    .unwrap();
                pos.play_unchecked(m);
                let k = pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0;
                if counts.get(&k).copied().unwrap_or(0) < min {
                    break;
                }
                node = node.children.entry(san.clone()).or_default();
            }
        }
        let mut text = String::new();
        tree.write(&mut text);
        writeln!(w, "{}", text.trim_end()).unwrap();
        eprintln!("{} positions in the tree", tree.size() - 1);
        return;
    }
    for (k, c) in counts.into_iter().filter(|&(_, c)| c >= 2) {
        writeln!(w, "{k}\t{c}").unwrap();
    }
}
