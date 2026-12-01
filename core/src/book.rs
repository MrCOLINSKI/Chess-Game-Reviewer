//! Opening book built from the lichess `chess-openings` dataset (CC0).
use crate::pgn::{replay, san_tokens};
use shakmaty::{zobrist::Zobrist64, CastlingMode, Chess, Color, EnPassantMode, Position};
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
            let mut parts = line.split('\t');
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

    /// For every position of a game, the opening reached so far: the deepest
    /// named book position up to that point (kept after the game leaves book).
    pub fn openings_along(&self, positions: &[Chess]) -> Vec<Option<Opening>> {
        let mut cur: Option<&Opening> = None;
        // Only games from the standard start can be in book.
        let mut in_book = positions.first() == Some(&Chess::default());
        positions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                if i > 0 && in_book {
                    in_book = self.contains(p);
                    if in_book {
                        cur = self.name(p).or(cur);
                    }
                }
                cur.cloned()
            })
            .collect()
    }
}

/// One named line of the book, for the openings trainer.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub eco: String,
    pub name: String,
    /// SAN moves from the start position.
    pub moves: Vec<String>,
    /// How the line usually goes on after its named moves, from master-game opening books
    /// (each move checked with Stockfish).
    pub book: Vec<String>,
    /// Stockfish's moves after that, filling short lines out to ten moves.
    pub engine: Vec<String>,
}

impl Line {
    /// "Sicilian Defense" for "Sicilian Defense: Najdorf Variation".
    pub fn family(&self) -> &str {
        self.name.split(':').next().unwrap_or(&self.name).trim()
    }
    /// The part after the family, if any.
    pub fn variation(&self) -> Option<&str> {
        self.name.split_once(':').map(|(_, v)| v.trim())
    }
    pub fn is_gambit(&self) -> bool {
        self.name.contains("Gambit")
    }
    /// The side the line is named for, judged from the most specific part of the name:
    /// defences and counterattacks are Black's; an attack or gambit belongs to whoever
    /// played the line's last move; otherwise the family decides.
    pub fn side(&self) -> Color {
        let black_word = |s: &str| {
            [
                "Defense",
                "Defence",
                "Countergambit",
                "Counterattack",
                "Counter-Gambit",
            ]
            .iter()
            .any(|w| s.contains(w))
        };
        let last = self.name.rsplit([':', ',']).next().unwrap_or(&self.name);
        if black_word(last) {
            Color::Black
        } else if last.contains("Attack") || last.contains("Gambit") {
            if self.moves.len() % 2 == 1 {
                Color::White
            } else {
                Color::Black
            }
        } else if black_word(self.family()) {
            Color::Black
        } else {
            Color::White
        }
    }
    /// The named moves, then the book continuation, then the engine's.
    pub fn full_moves(&self) -> Vec<String> {
        [&self.moves[..], &self.book, &self.engine].concat()
    }
    /// Start position plus the position after each move of `full_moves`, and the moves.
    pub fn play(&self) -> (Vec<Chess>, Vec<shakmaty::Move>) {
        replay(Chess::default(), CastlingMode::Standard, &self.full_moves())
            .map(|(p, m)| (p, m.into_iter().map(|m| m.mv).collect()))
            .unwrap_or_else(|_| (vec![Chess::default()], Vec::new()))
    }
}

/// Every line of the book, in ECO order (the index is stable for a given dataset).
pub fn lines() -> &'static [Line] {
    static LINES: OnceLock<Vec<Line>> = OnceLock::new();
    LINES.get_or_init(|| {
        DATA.lines()
            .filter_map(|l| {
                let mut p = l.split('\t');
                Some(Line {
                    eco: p.next()?.into(),
                    name: p.next()?.into(),
                    moves: san_tokens(p.next()?),
                    book: san_tokens(p.next().unwrap_or("")),
                    engine: san_tokens(p.next().unwrap_or("")),
                })
            })
            .collect()
    })
}

/// Opening name from a chess.com `ECOUrl` header, e.g.
/// ".../openings/Philidor-Defense-3...Bg4" -> "Philidor Defense".
pub fn name_from_eco_url(url: &str) -> Option<String> {
    let slug = url.trim_end_matches('/').rsplit('/').next()?;
    let words: Vec<&str> = slug
        .split('-')
        .take_while(|w| !w.starts_with(|c: char| c.is_ascii_digit()))
        .filter(|w| !w.is_empty())
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// Folds a name or search for matching: lower case, no accents or apostrophes, hyphens as
/// spaces, British spellings as American ("King's Gambit" and "kings gambit" agree).
pub fn search_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            'š' => 's',
            'ž' => 'z',
            'ł' => 'l',
            '\'' | '\u{2019}' | '\u{2018}' | '`' | '.' | ',' | ':' | ';' | '(' | ')' => continue,
            '-' | '/' | '_' => ' ',
            c => c,
        };
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        out.push(c);
    }
    out.trim_end()
        .replace("defence", "defense")
        .replace("centre", "center")
}

/// Whether a search matches an opening name: every word appears (any order), or the
/// whole search does with spaces ignored ("carokann").
pub fn name_matches(name: &str, query: &str) -> bool {
    key_matches(&search_key(name), &search_key(query))
}

/// `name_matches` on keys already folded with `search_key` (for searching many names).
pub fn key_matches(n: &str, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    q.split(' ').all(|w| n.contains(w)) || n.replace(' ', "").contains(&q.replace(' ', ""))
}

/// How well a line's name answers a search (lower is better), so the opening someone
/// named comes before lines that only mention it: the family itself, then families
/// starting with the words, then variations starting with them, then any other match.
pub fn search_rank(name: &str, q: &str) -> u8 {
    let squash = |s: &str| s.replace(' ', "");
    let starts = |k: &str| k.starts_with(q) || squash(k).starts_with(&squash(q));
    let (fam, var) = match name.split_once(':') {
        Some((f, v)) => (search_key(f), search_key(v)),
        None => (search_key(name), String::new()),
    };
    if fam == q || squash(&fam) == squash(q) {
        0
    } else if starts(&fam) {
        1
    } else if key_matches(&fam, q) {
        2
    } else if starts(&var) {
        3
    } else {
        4
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_line_plays() {
        let all = super::lines();
        assert!(all.len() > 3000);
        for l in all {
            assert_eq!(l.play().1.len(), l.full_moves().len(), "{}", l.name);
        }
        let najdorf = all
            .iter()
            .find(|l| l.name == "Sicilian Defense: Najdorf Variation")
            .unwrap();
        assert_eq!(najdorf.family(), "Sicilian Defense");
        assert_eq!(najdorf.side(), shakmaty::Color::Black);
        assert!(all
            .iter()
            .any(|l| l.is_gambit() && l.side() == shakmaty::Color::White));
    }

    use super::*;
    use crate::pgn::parse;

    #[test]
    fn knows_main_lines() {
        let b = Book::get();
        let g = parse("1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6 6. h4").unwrap();
        assert!(b.contains(&g.positions[1]));
        assert!(b.contains(&g.positions[10]));
        let o = b.openings_along(&g.positions).pop().flatten().unwrap();
        assert!(o.name.contains("Najdorf"), "{}", o.name);
        assert!(o.eco.starts_with('B'));
    }

    #[test]
    fn openings_per_ply() {
        let g = parse("1. e4 c5 2. Nf3 d6 3. h4 Nf6 4. d4").unwrap();
        let o = Book::get().openings_along(&g.positions);
        assert_eq!(o.len(), g.positions.len());
        assert!(o[0].is_none());
        assert!(o[2].as_ref().unwrap().name.starts_with("Sicilian"));
        // after leaving book the last known opening stays
        assert_eq!(o[7], o[5]);
    }

    #[test]
    fn eco_url_names() {
        assert_eq!(
            name_from_eco_url("https://www.chess.com/openings/Philidor-Defense-3...Bg4").as_deref(),
            Some("Philidor Defense")
        );
        assert_eq!(
            name_from_eco_url("https://www.chess.com/openings/Italian-Game-Two-Knights-Defense")
                .as_deref(),
            Some("Italian Game Two Knights Defense")
        );
        assert_eq!(name_from_eco_url(""), None);
    }

    #[test]
    fn rejects_nonsense() {
        let b = Book::get();
        let g = parse("1. e4 e5 2. Ke2 Ke7 3. Ka6").err();
        assert!(g.is_some());
        let g = parse("1. h4 h5 2. Rh3 Rh6 3. Ra3 Ra6").unwrap();
        assert!(!b.contains(&g.positions[6]));
    }

    #[test]
    fn search_is_forgiving() {
        assert!(name_matches("King's Gambit Accepted", "kings gambit"));
        assert!(name_matches("King's Gambit Accepted", "King’s"));
        assert!(name_matches("King's Gambit Accepted", "gambit king"));
        assert!(name_matches(
            "Caro-Kann Defense: Advance Variation",
            "caro kann defence"
        ));
        assert!(name_matches(
            "Caro-Kann Defense: Advance Variation",
            "carokann"
        ));
        assert!(name_matches("Réti Opening", "reti"));
        assert!(name_matches("Queen's Gambit Declined", "QUEENS GAMBIT"));
        assert!(!name_matches("Queen's Gambit Declined", "kings"));
        assert!(name_matches("Anything", "  "));
    }

    #[test]
    fn search_puts_the_named_opening_first() {
        let top = |q: &str| {
            let qk = super::search_key(q);
            let mut hits: Vec<&super::Line> = super::lines()
                .iter()
                .filter(|l| super::key_matches(&super::search_key(&l.name), &qk))
                .collect();
            hits.sort_by_key(|l| (super::search_rank(&l.name, &qk), l.moves.len()));
            hits[0].name.clone()
        };
        assert!(top("Caro-Kann").starts_with("Caro-Kann Defense"), "{}", top("Caro-Kann"));
        assert!(!top("London").contains("Accelerated"), "{}", top("London"));
        assert_eq!(top("kings gambit"), "King's Gambit");
        assert!(top("Sicilian").starts_with("Sicilian Defense"));
        assert!(top("najdorf").contains("Najdorf"));
        assert!(top("smith morra").contains("Smith-Morra"));
    }
}
