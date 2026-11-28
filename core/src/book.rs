//! Opening book built from the lichess `chess-openings` dataset (CC0).
use crate::pgn::{replay, san_tokens};
use shakmaty::{zobrist::Zobrist64, CastlingMode, Chess, EnPassantMode, Position};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const DATA: &str = include_str!("../data/openings.tsv");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub eco: String,
    pub name: String,
}

pub struct Book {
    known: HashSet<u64>,
    named: HashMap<u64, Opening>,
}

fn key(pos: &Chess) -> u64 {
    pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0
}

impl Book {
    fn build() -> Book {
        let mut known = HashSet::new();
        let mut named = HashMap::new();
        for line in DATA.lines() {
            let mut parts = line.splitn(3, '\t');
            let (Some(eco), Some(name), Some(pgn)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let toks = san_tokens(pgn);
            let Ok((positions, _)) = replay(Chess::default(), CastlingMode::Standard, &toks) else {
                continue;
            };
            for p in &positions[1..] {
                known.insert(key(p));
            }
            if let Some(last) = positions.last() {
                // Shorter (more general) names win only if nothing set yet.
                named.entry(key(last)).or_insert_with(|| Opening {
                    eco: eco.to_string(),
                    name: name.to_string(),
                });
            }
        }
        Book { known, named }
    }

    pub fn get() -> &'static Book {
        static BOOK: OnceLock<Book> = OnceLock::new();
        BOOK.get_or_init(Book::build)
    }

    pub fn contains(&self, pos: &Chess) -> bool {
        self.known.contains(&key(pos))
    }

    pub fn name(&self, pos: &Chess) -> Option<&Opening> {
        self.named.get(&key(pos))
    }

    /// Deepest named opening along a game's positions (only while still in book).
    pub fn opening_of(&self, positions: &[Chess]) -> Option<Opening> {
        let mut best = None;
        for p in positions.iter().skip(1) {
            if !self.contains(p) {
                break;
            }
            if let Some(o) = self.name(p) {
                best = Some(o.clone());
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgn::parse;

    #[test]
    fn knows_main_lines() {
        let b = Book::get();
        let g = parse("1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6 6. h4").unwrap();
        assert!(b.contains(&g.positions[1]));
        assert!(b.contains(&g.positions[10]));
        let o = b.opening_of(&g.positions).unwrap();
        assert!(o.name.contains("Najdorf"), "{}", o.name);
        assert!(o.eco.starts_with('B'));
    }

    #[test]
    fn rejects_nonsense() {
        let b = Book::get();
        let g = parse("1. e4 e5 2. Ke2 Ke7 3. Ka6").err();
        assert!(g.is_some());
        let g = parse("1. h4 h5 2. Rh3 Rh6 3. Ra3 Ra6").unwrap();
        assert!(!b.contains(&g.positions[6]));
    }
}
