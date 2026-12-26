//! Opening book built from the lichess `chess-openings` dataset (CC0).
//!
//! `data/openings.txt` has one opening per line, tab-separated: ECO code, name, the named
//! moves ("1. e4 c5 2. Nf3"), then how the line usually goes on (master-game books, then
//! Stockfish), as plain SAN. Native builds compile the file in. The web app leaves it out of
//! its WebAssembly, where it would be a third of the download, and fetches it instead: it
//! hands the text over with [`set_data`] before showing anything that needs the book.
use crate::pgn::replay;
use shakmaty::{
    san::{San, SanPlus},
    zobrist::Zobrist64,
    CastlingMode, Chess, Color, EnPassantMode, Position,
};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::OnceLock;

static DATA: OnceLock<&'static str> = OnceLock::new();
static MASTER: OnceLock<Master> = OnceLock::new();

/// What master games say about the book (`tools book_stats`, from Lichess broadcast games,
/// CC0), so a review calls moves Book about as long as chess.com does: `extra` positions
/// they reach often beyond the named lines, and `rare` named-line positions they hardly ever
/// reach (still named, but not Book). Positions are the top 32 bits of their key.
#[derive(Default)]
struct Master {
    extra: Vec<u32>,
    rare: Vec<u32>,
}

fn put_varint(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn get_varint(bytes: &mut impl Iterator<Item = u8>) -> Option<u32> {
    let (mut v, mut shift) = (0u32, 0u32);
    loop {
        let b = bytes.next()?;
        v |= u32::from(b & 0x7f).checked_shl(shift).unwrap_or(0);
        if b & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
    }
}

/// `data/master_book.bin`: the number of `extra` positions, then both sorted lists as gaps.
pub fn encode_master(extra: Vec<u32>, rare: Vec<u32>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut lists = [extra, rare];
    for l in &mut lists {
        l.sort_unstable();
        l.dedup();
    }
    put_varint(&mut out, lists[0].len() as u32);
    for l in &lists {
        let mut prev = 0u32;
        for &t in l {
            put_varint(&mut out, t - prev);
            prev = t;
        }
    }
    out
}

/// None when the bytes aren't the file (an HTML error page, say): its positions are spread
/// over every 32-bit value, so the last `extra` one is always large.
fn decode_master(bytes: &[u8]) -> Option<Master> {
    let mut it = bytes.iter().copied();
    let n = get_varint(&mut it)? as usize;
    let mut lists = [Vec::with_capacity(n.min(bytes.len())), Vec::new()];
    let (mut cur, mut i) = (0u32, 0usize);
    while let Some(gap) = get_varint(&mut it) {
        if i == n {
            cur = 0;
        }
        cur = cur.wrapping_add(gap);
        lists[(i >= n) as usize].push(cur);
        i += 1;
    }
    let [extra, rare] = lists;
    let whole = extra.len() == n && extra.last().is_some_and(|&t| t > u32::MAX / 2);
    whole.then_some(Master { extra, rare })
}

/// Supplies `data/master_book.bin`. Returns false, keeping nothing, when the bytes aren't
/// that file. The first copy stays.
pub fn set_master(bytes: &[u8]) -> bool {
    let Some(m) = decode_master(bytes) else {
        return false;
    };
    let _ = MASTER.set(m);
    true
}

/// Whether everything a review grades with is there: the lines and the master-game
/// positions. The openings pages only need the lines ([`is_loaded`]).
pub fn can_grade() -> bool {
    is_loaded() && master_loaded()
}

fn master_loaded() -> bool {
    cfg!(not(target_arch = "wasm32")) || MASTER.get().is_some()
}

fn master() -> &'static Master {
    #[cfg(not(target_arch = "wasm32"))]
    {
        MASTER.get_or_init(|| {
            decode_master(include_bytes!("../data/master_book.bin")).expect("bundled file")
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        static NONE: Master = Master {
            extra: Vec::new(),
            rare: Vec::new(),
        };
        MASTER.get().unwrap_or(&NONE)
    }
}

/// Supplies the opening data: the text of `data/openings.txt`. Returns false, keeping
/// nothing, when the text isn't the book (an HTML error page, say). The first copy stays.
pub fn set_data(text: String) -> bool {
    if !looks_like_book(&text) {
        return false;
    }
    if DATA.get().is_none() {
        // Kept for the life of the page: every line borrows its moves from it.
        let _ = DATA.set(Box::leak(text.into_boxed_str()));
    }
    true
}

/// Whether the lines are there (always, in native builds). Not enough to grade a review:
/// see [`can_grade`].
pub fn is_loaded() -> bool {
    data().is_some()
}

/// First line shaped like "A00<TAB>Name<TAB>moves".
fn looks_like_book(text: &str) -> bool {
    let Some(first) = text.lines().next() else {
        return false;
    };
    let mut fields = first.split('\t');
    let eco_ok = fields.next().is_some_and(|eco| {
        let b = eco.as_bytes();
        b.len() == 3 && b[0].is_ascii_uppercase() && b[1..].iter().all(u8::is_ascii_digit)
    });
    eco_ok && fields.next().is_some_and(|name| !name.is_empty()) && fields.next().is_some()
}

fn data() -> Option<&'static str> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Some(DATA.get_or_init(|| include_str!("../data/openings.txt")))
    }
    #[cfg(target_arch = "wasm32")]
    {
        DATA.get().copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opening {
    pub eco: &'static str,
    pub name: &'static str,
}

/// Zobrist keys are random already: use them as their own hash.
#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(b);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

type ByKey = BuildHasherDefault<KeyHasher>;

/// The named lines going through a position.
#[derive(Clone, Copy)]
struct Through {
    count: u32,
    /// The shortest of them (index into [`lines`]).
    main: u32,
}

pub struct Book {
    known: HashMap<u64, Through, ByKey>,
    named: HashMap<u64, Opening, ByKey>,
}

fn key(pos: &Chess) -> u64 {
    pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0
}

/// The position after `san`, if it's a legal move in `pos`.
fn play_san(pos: &Chess, san: &str) -> Option<Chess> {
    let m = San::from_ascii(san.as_bytes()).ok()?.to_move(pos).ok()?;
    let mut next = pos.clone();
    next.play_unchecked(m);
    Some(next)
}

impl Book {
    fn build(lines: &[Line]) -> Book {
        // Lines share long beginnings (every Sicilian starts 1. e4 c5): visit them in move
        // order and replay only the moves after the part shared with the line before.
        let mut order: Vec<usize> = (0..lines.len()).collect();
        order.sort_unstable_by(|&a, &b| lines[a].moves.cmp(&lines[b].moves));
        let start = Chess::default();
        let mut known: HashMap<u64, Through, ByKey> =
            HashMap::with_capacity_and_hasher(16_384, ByKey::default());
        let mut end_key: Vec<Option<u64>> = vec![None; lines.len()];
        // The previous line's moves, with the position after each and its key.
        let mut path: Vec<(&str, Chess, u64)> = Vec::new();
        for &i in &order {
            let moves = &lines[i].moves;
            let shared = path
                .iter()
                .zip(moves)
                .take_while(|((a, _, _), b)| a == *b)
                .count();
            path.truncate(shared);
            let mut complete = true;
            for &san in &moves[shared..] {
                let pos = path.last().map_or(&start, |(_, p, _)| p);
                let Some(next) = play_san(pos, san) else {
                    complete = false;
                    break;
                };
                let k = key(&next);
                path.push((san, next, k));
            }
            for (_, _, k) in &path {
                let t = known.entry(*k).or_insert(Through {
                    count: 0,
                    main: i as u32,
                });
                t.count += 1;
                if (moves.len(), i) < (lines[t.main as usize].moves.len(), t.main as usize) {
                    t.main = i as u32;
                }
            }
            if complete {
                end_key[i] = Some(path.last().map_or_else(|| key(&start), |(_, _, k)| *k));
            }
        }
        // A position takes the name of the first line (in ECO order) that ends there.
        let mut named = HashMap::with_capacity_and_hasher(lines.len(), ByKey::default());
        for (l, k) in lines.iter().zip(&end_key) {
            if let Some(k) = *k {
                named.entry(k).or_insert(Opening {
                    eco: l.eco,
                    name: l.name,
                });
            }
        }
        Book { known, named }
    }

    /// The book, built on first use. Empty (and not kept) while the data isn't loaded.
    pub fn get() -> &'static Book {
        static BOOK: OnceLock<Book> = OnceLock::new();
        static EMPTY: OnceLock<Book> = OnceLock::new();
        if !is_loaded() {
            return EMPTY.get_or_init(|| Book {
                known: HashMap::default(),
                named: HashMap::default(),
            });
        }
        BOOK.get_or_init(|| Book::build(lines()))
    }

    /// Whether a move into `pos` is Book in a review: on a named line masters do play, or
    /// often reached in master games.
    pub fn contains(&self, pos: &Chess) -> bool {
        let k = key(pos);
        let top = (k >> 32) as u32;
        let m = master();
        (self.known.contains_key(&k) && m.rare.binary_search(&top).is_err())
            || m.extra.binary_search(&top).is_ok()
    }

    /// On a named line or often reached in master games: how far opening names follow a game.
    pub fn reaches(&self, pos: &Chess) -> bool {
        let k = key(pos);
        self.known.contains_key(&k) || master().extra.binary_search(&((k >> 32) as u32)).is_ok()
    }

    /// Only the named lines and their continuations (what the opening trainer teaches).
    pub fn on_line(&self, pos: &Chess) -> bool {
        self.known.contains_key(&key(pos))
    }

    /// The moves the named lines play in `pos`, whatever order of moves led there: the move,
    /// the shortest line that plays it (index into [`lines`]), and how many do. Those with
    /// the most lines come first.
    pub fn moves_at(&self, pos: &Chess) -> Vec<(SanPlus, usize, usize)> {
        let mut out: Vec<(SanPlus, usize, usize)> = pos
            .legal_moves()
            .into_iter()
            .filter_map(|m| {
                let mut next = pos.clone();
                next.play_unchecked(m);
                let t = self.known.get(&key(&next))?;
                Some((
                    SanPlus::from_move(pos.clone(), m),
                    t.main as usize,
                    t.count as usize,
                ))
            })
            .collect();
        out.sort_by_key(|&(_, line, n)| (std::cmp::Reverse(n), line));
        out
    }

    /// Keys of every named-line position.
    pub fn line_keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.known.keys().copied()
    }

    pub fn name(&self, pos: &Chess) -> Option<&Opening> {
        self.named.get(&key(pos))
    }

    /// For every position of a game, the opening reached so far: the deepest
    /// named book position up to that point (kept after the game leaves book).
    pub fn openings_along(&self, positions: &[Chess]) -> Vec<Option<Opening>> {
        let mut cur: Option<Opening> = None;
        // Only games from the standard start can be in book.
        let mut in_book = positions.first() == Some(&Chess::default());
        positions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                if i > 0 && in_book {
                    in_book = self.reaches(p);
                    if in_book {
                        cur = self.name(p).copied().or(cur);
                    }
                }
                cur
            })
            .collect()
    }
}

/// One named line of the book, for the openings trainer. Borrows from the book's text.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub eco: &'static str,
    pub name: &'static str,
    /// SAN moves from the start position.
    pub moves: Vec<&'static str>,
    /// The usual continuation (space-separated SAN), split on demand by [`Line::book`].
    book_text: &'static str,
    /// Stockfish's moves after that (space-separated SAN), see [`Line::engine`].
    engine_text: &'static str,
    /// For a name several lines share ("Caro-Kann Defense" is seven): the moves that tell
    /// this one apart, e.g. "2. Nc3 d5". None for a unique name and for the group's root.
    pub detail: Option<String>,
    /// Whether White played the last named move of the shortest line with this name, which
    /// is the move the name is for.
    named_by_white: bool,
    /// Games (of those counted by `tools line_counts`) that came to a position of this name.
    pub reached: u32,
    /// Games in which this line's was the last named position.
    pub last: u32,
}

/// The SAN moves of a book column ("1. e4 c5 2. Nf3" or "Nf3 d6"), move numbers dropped.
fn sans(column: &'static str) -> impl Iterator<Item = &'static str> {
    column
        .split_ascii_whitespace()
        .filter(|t| !t.ends_with('.'))
}

impl Line {
    /// The name, with the telling moves when other lines share it:
    /// "Caro-Kann Defense (2. Nc3 d5)".
    pub fn title(&self) -> String {
        match &self.detail {
            Some(d) => format!("{} ({d})", self.name),
            None => self.name.to_string(),
        }
    }
    /// "Sicilian Defense" for "Sicilian Defense: Najdorf Variation".
    pub fn family(&self) -> &'static str {
        self.name.split(':').next().unwrap_or(self.name).trim()
    }
    /// The part after the family, if any.
    pub fn variation(&self) -> Option<&'static str> {
        self.name.split_once(':').map(|(_, v)| v.trim())
    }
    pub fn is_gambit(&self) -> bool {
        self.name.contains("Gambit")
    }
    /// How the line usually goes on after its named moves, from master-game opening books
    /// (each move checked with Stockfish).
    pub fn book(&self) -> Vec<&'static str> {
        sans(self.book_text).collect()
    }
    /// Stockfish's moves after the book continuation, filling short lines out.
    pub fn engine(&self) -> Vec<&'static str> {
        sans(self.engine_text).collect()
    }
    /// The side the line is named for, judged from the most specific part of the name:
    /// defences and counterattacks are Black's; attacks are White's but for a few; a gambit
    /// belongs to whoever played the move it is named for; otherwise the family decides.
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
        let last = self.name.rsplit([':', ',']).next().unwrap_or(self.name);
        if black_word(last) {
            Color::Black
        } else if last.contains("Attack") {
            let blacks = ["Marshall Attack", "Wing Attack", "Botvinnik Attack"];
            if !self.named_by_white && blacks.iter().any(|a| last.contains(a)) {
                Color::Black
            } else {
                Color::White
            }
        } else if last.contains("Gambit") {
            if self.named_by_white {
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
    pub fn full_moves(&self) -> Vec<&'static str> {
        self.moves
            .iter()
            .copied()
            .chain(sans(self.book_text))
            .chain(sans(self.engine_text))
            .collect()
    }
    /// Start position plus the position after each move of `full_moves`, and the moves.
    pub fn play(&self) -> (Vec<Chess>, Vec<shakmaty::Move>) {
        replay(Chess::default(), CastlingMode::Standard, &self.full_moves())
            .map(|(p, m)| (p, m.into_iter().map(|m| m.mv).collect()))
            .unwrap_or_else(|_| (vec![Chess::default()], Vec::new()))
    }
}

/// Every line of the book, in ECO order (the index is stable for a given dataset).
/// Empty while the data isn't loaded.
pub fn lines() -> &'static [Line] {
    static LINES: OnceLock<Vec<Line>> = OnceLock::new();
    match data() {
        Some(d) => LINES.get_or_init(|| parse_lines(d)),
        None => &[],
    }
}

fn parse_lines(data: &'static str) -> Vec<Line> {
    let mut lines: Vec<Line> = data
        .lines()
        .filter_map(|l| {
            let mut p = l.split('\t');
            let (eco, name) = (p.next()?, p.next()?);
            let moves: Vec<&str> = sans(p.next()?).collect();
            let (book_text, engine_text) = (p.next().unwrap_or(""), p.next().unwrap_or(""));
            let mut counts = p.next().unwrap_or("").split(' ').map(|n| n.parse().ok());
            let mut count = || counts.next().flatten().unwrap_or(0);
            Some(Line {
                eco,
                name,
                named_by_white: moves.len() % 2 == 1,
                moves,
                book_text,
                engine_text,
                reached: count(),
                last: count(),
                detail: None,
            })
        })
        .collect();
    let mut groups: HashMap<&'static str, Vec<usize>> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        groups.entry(l.name).or_default().push(i);
    }
    for idx in groups.values().filter(|g| g.len() > 1) {
        let details = telling_moves(&idx.iter().map(|&i| &lines[i].moves[..]).collect::<Vec<_>>());
        let shortest = idx.iter().map(|&i| lines[i].moves.len()).min();
        for (&i, d) in idx.iter().zip(details) {
            lines[i].named_by_white = shortest.is_some_and(|n| n % 2 == 1);
            lines[i].detail = d;
        }
    }
    lines
}

/// For move lists sharing one name: the moves that tell each apart. After the moves they all
/// share, the fewest last moves (at least four, or all of the rest) no other list ends with;
/// "…" marks moves left out. None for the list that is just the shared moves.
fn telling_moves(group: &[&[&'static str]]) -> Vec<Option<String>> {
    let shared = (0..)
        .take_while(|&k| {
            group.iter().all(|m| m.len() > k) && group.iter().all(|m| m[k] == group[0][k])
        })
        .count();
    group
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let rest = m.len() - shared;
            if rest == 0 {
                return None;
            }
            let ends_alike = |k: usize| {
                group
                    .iter()
                    .enumerate()
                    .any(|(j, o)| j != i && o.len() >= k && o[o.len() - k..] == m[m.len() - k..])
            };
            let mut k = rest.min(4);
            while k < rest && ends_alike(k) {
                k += 1;
            }
            let start = m.len() - k;
            let mut out = if k < rest {
                "\u{2026} ".to_string()
            } else {
                String::new()
            };
            for (n, san) in m[start..].iter().enumerate() {
                let ply = start + n;
                if n > 0 {
                    out.push(' ');
                }
                if ply % 2 == 0 {
                    out.push_str(&format!("{}. ", ply / 2 + 1));
                } else if n == 0 {
                    out.push_str(&format!("{}... ", ply / 2 + 1));
                }
                out.push_str(san);
            }
            Some(out)
        })
        .collect()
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

/// A search folded with [`search_key`], with other names and common misspellings turned into
/// the name the book uses.
pub fn search_query(q: &str) -> String {
    const SAME: [(&str, &str); 14] = [
        ("petroff", "petrov"),
        ("russian game", "petrov"),
        ("qgd", "queens gambit declined"),
        ("qga", "queens gambit accepted"),
        ("kid", "kings indian defense"),
        ("gruenfeld", "grunfeld"),
        ("karo kann", "caro kann"),
        ("karokann", "caro kann"),
        ("sicillian", "sicilian"),
        ("cicilian", "sicilian"),
        ("center counter", "scandinavian"),
        ("volga gambit", "benko gambit"),
        ("spanish", "ruy lopez"),
        ("spanish game", "ruy lopez"),
    ];
    let key = search_key(q);
    SAME.iter()
        .find(|(k, _)| *k == key)
        .map_or(key, |(_, to)| to.to_string())
}

/// The moves in a search like "1. e4 e5 2. Nf3" or "e4 e5 nf3", lower case; `None` when it
/// isn't at least two moves.
pub fn searched_moves(q: &str) -> Option<Vec<String>> {
    let moves: Vec<String> = q
        .split(|c: char| c.is_whitespace() || c == '.')
        .filter(|w| !w.is_empty() && !w.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_lowercase)
        .collect();
    let is_move = |m: &String| {
        m.starts_with("o-o")
            || (m.len() >= 2
                && m.bytes().all(|b| b"abcdefgh12345678nbrqkx+#".contains(&b))
                && m.trim_end_matches(['+', '#'])
                    .ends_with(|c: char| c.is_ascii_digit()))
    };
    (moves.len() >= 2 && moves.iter().all(is_move)).then_some(moves)
}

/// Whether a search matches a name, both folded with `search_key`: every word appears (any
/// order), or the whole search does with spaces ignored ("carokann").
pub fn key_matches(n: &str, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    q.split(' ').all(|w| n.contains(w)) || n.replace(' ', "").contains(&q.replace(' ', ""))
}

fn no_spaces(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars().filter(|&c| c != ' ')
}

/// `k` starts with `q`, or does once spaces are ignored in both.
fn starts_loosely(k: &str, q: &str) -> bool {
    if k.starts_with(q) {
        return true;
    }
    let mut k = no_spaces(k);
    no_spaces(q).all(|c| k.next() == Some(c))
}

/// A line's name folded for searching (see [`search_key`]): the whole name, plus its
/// family and variation parts for ranking results.
pub struct NameKey {
    full: String,
    family: String,
    variation: String,
}

impl NameKey {
    pub fn new(name: &str) -> NameKey {
        let (family, variation) = name.split_once(':').unwrap_or((name, ""));
        NameKey {
            full: search_key(name),
            family: search_key(family),
            variation: search_key(variation),
        }
    }

    /// Whether a search, folded with `search_key`, matches the name.
    pub fn matches(&self, q: &str) -> bool {
        key_matches(&self.full, q)
    }

    /// How well the name answers a folded search (lower is better), so the opening someone
    /// named comes before lines that only mention it: the family itself, then families
    /// starting with the words, then variations starting with them, then any other match.
    pub fn rank(&self, q: &str) -> u8 {
        let fam = self.family.as_str();
        if fam == q || no_spaces(fam).eq(no_spaces(q)) {
            0
        } else if starts_loosely(fam, q) {
            1
        } else if key_matches(fam, q) {
            2
        } else if starts_loosely(&self.variation, q) {
            3
        } else {
            4
        }
    }
}

/// Every line's [`NameKey`], in `lines()` order, worked out once.
pub fn name_keys() -> &'static [NameKey] {
    static KEYS: OnceLock<Vec<NameKey>> = OnceLock::new();
    if !is_loaded() {
        return &[];
    }
    KEYS.get_or_init(|| lines().iter().map(|l| NameKey::new(l.name)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgn::{parse, san_tokens};
    use std::collections::HashSet;

    fn name_matches(name: &str, query: &str) -> bool {
        NameKey::new(name).matches(&search_key(query))
    }

    #[test]
    fn every_line_plays() {
        let all = lines();
        assert!(all.len() > 3000);
        for l in all {
            assert_eq!(l.play().1.len(), l.full_moves().len(), "{}", l.name);
        }
        let najdorf = all
            .iter()
            .find(|l| l.name == "Sicilian Defense: Najdorf Variation")
            .unwrap();
        assert_eq!(najdorf.family(), "Sicilian Defense");
        assert_eq!(najdorf.side(), Color::Black);
        assert!(all
            .iter()
            .any(|l| l.is_gambit() && l.side() == Color::White));
    }

    /// Lines are practised from the side they are named for, whoever moved last.
    #[test]
    fn sides_follow_the_name() {
        let sides = |name: &str| {
            let v: Vec<Color> = lines()
                .iter()
                .filter(|l| l.name == name)
                .map(Line::side)
                .collect();
            assert!(!v.is_empty(), "{name}");
            v
        };
        for (name, side) in [
            (
                "Sicilian Defense: Dragon Variation, Yugoslav Attack",
                Color::White,
            ),
            ("Caro-Kann Defense: Panov Attack", Color::White),
            ("Pirc Defense: Austrian Attack", Color::White),
            ("Ruy Lopez: Marshall Attack", Color::Black),
            ("Benko Gambit", Color::Black),
            ("Italian Game: Evans Gambit", Color::White),
            ("King's Gambit", Color::White),
            ("Caro-Kann Defense", Color::Black),
        ] {
            assert!(sides(name).iter().all(|s| *s == side), "{name}");
        }
    }

    /// The quick column split agrees with the PGN tokenizer on every line.
    #[test]
    fn columns_split_like_pgn() {
        let raw: Vec<&str> = data().unwrap().lines().collect();
        assert_eq!(raw.len(), lines().len());
        for (text, l) in raw.iter().zip(lines()) {
            let cols: Vec<&str> = text.split('\t').collect();
            assert_eq!(l.moves, san_tokens(cols[2]), "{}", l.name);
            assert_eq!(l.book(), san_tokens(cols[3]), "{}", l.name);
            assert_eq!(l.engine(), san_tokens(cols[4]), "{}", l.name);
        }
    }

    /// The shared-prefix build gives exactly what replaying every line from scratch does.
    #[test]
    fn build_matches_full_replay() {
        let (mut known, mut named) = (HashSet::new(), HashMap::new());
        for l in lines() {
            let (positions, _) =
                replay(Chess::default(), CastlingMode::Standard, &l.moves).unwrap();
            for p in &positions[1..] {
                known.insert(key(p));
            }
            named
                .entry(key(positions.last().unwrap()))
                .or_insert((l.eco, l.name));
        }
        let b = Book::get();
        assert_eq!(b.known.len(), known.len());
        assert!(known.iter().all(|k| b.known.contains_key(k)));
        assert_eq!(b.named.len(), named.len());
        for (k, (eco, name)) in named {
            assert_eq!(b.named[&k], Opening { eco, name });
        }
    }

    /// Every line can be told apart by its title.
    #[test]
    fn titles_are_unique() {
        let mut seen = HashSet::new();
        for l in lines() {
            assert!(seen.insert(l.title()), "{}", l.title());
        }
        let caro: Vec<String> = lines()
            .iter()
            .filter(|l| l.name == "Caro-Kann Defense")
            .map(Line::title)
            .collect();
        assert!(caro.contains(&"Caro-Kann Defense".to_string()));
        assert!(
            caro.contains(&"Caro-Kann Defense (2. Nc3 d5)".to_string()),
            "{caro:?}"
        );
        assert!(lines()
            .iter()
            .filter_map(|l| l.detail.as_ref())
            .all(|d| d.len() < 80));
    }

    /// The review's data is either the real file or missing, never something else.
    #[test]
    fn master_file_is_checked() {
        let m = decode_master(include_bytes!("../data/master_book.bin")).unwrap();
        assert!(m.extra.len() > 1000 && !m.rare.is_empty());
        assert!(m.extra.is_sorted() && m.rare.is_sorted());
        assert!(decode_master(b"").is_none());
        let page = "<!doctype html><html><body>Not found</body></html>".repeat(40);
        assert!(decode_master(page.as_bytes()).is_none());
        assert!(can_grade());
    }

    /// Book moves are found by position: the Queen's Gambit from 1. c4 too.
    #[test]
    fn moves_at_follows_transpositions() {
        let b = Book::get();
        let a = parse("1. d4 d5 2. c4").unwrap();
        let c = parse("1. c4 d5 2. d4").unwrap();
        let at = |g: &crate::pgn::Game| b.moves_at(g.positions.last().unwrap());
        assert_eq!(at(&a), at(&c));
        let (top, line, n) = &at(&c)[0];
        assert!(*n > 100, "{top} {n}");
        assert!(lines()[*line].name.starts_with("Queen's Gambit"));
        let end = parse("1. h4 h5 2. Rh3 Rh6").unwrap();
        assert!(at(&end).is_empty());
    }

    #[test]
    fn rejects_other_text() {
        assert!(!looks_like_book("<!doctype html><html>"));
        assert!(!looks_like_book(""));
        assert!(looks_like_book("A00\tAmar Opening\t1. Nh3\tNf6\td4"));
        assert!(!set_data("<html>not the book</html>".into()));
    }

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
    fn search_by_other_names_and_moves() {
        assert_eq!(search_query("Petroff"), "petrov");
        assert_eq!(search_query("Najdorf"), "najdorf");
        for q in [
            "petroff",
            "qgd",
            "qga",
            "kid",
            "gruenfeld",
            "karo kann",
            "center counter",
            "volga gambit",
            "spanish",
        ] {
            let k = search_query(q);
            assert!(name_keys().iter().any(|n| n.rank(&k) <= 1), "{q}");
        }
        let moves = |q: &str| searched_moves(q).map(|m| m.join(" "));
        assert_eq!(moves("1.e4 c5 2. Nf3").as_deref(), Some("e4 c5 nf3"));
        assert_eq!(moves("e4 e5 nf3").as_deref(), Some("e4 e5 nf3"));
        assert_eq!(moves("kings gambit"), None);
        assert_eq!(moves("dutch a6"), None);
    }

    #[test]
    fn search_puts_the_named_opening_first() {
        let top = |q: &str| {
            let qk = search_key(q);
            let keys = name_keys();
            let mut hits: Vec<usize> = (0..lines().len())
                .filter(|&i| keys[i].matches(&qk))
                .collect();
            hits.sort_by_key(|&i| (keys[i].rank(&qk), lines()[i].moves.len()));
            lines()[hits[0]].name
        };
        assert!(
            top("Caro-Kann").starts_with("Caro-Kann Defense"),
            "{}",
            top("Caro-Kann")
        );
        assert!(!top("London").contains("Accelerated"), "{}", top("London"));
        assert_eq!(top("kings gambit"), "King's Gambit");
        assert!(top("Sicilian").starts_with("Sicilian Defense"));
        assert!(top("najdorf").contains("Najdorf"));
        assert!(top("smith morra").contains("Smith-Morra"));
    }

    /// The cheap ranking gives what squashing both strings would.
    #[test]
    fn loose_prefix_matches_squashed_strings() {
        let squash = |s: &str| s.replace(' ', "");
        for (k, q) in [
            ("caro kann defense", "carokann"),
            ("caro kann defense", "caro k"),
            ("kings gambit", "king s"),
            ("kings gambit", "queens"),
            ("", "a"),
            ("abc", ""),
        ] {
            assert_eq!(
                starts_loosely(k, q),
                k.starts_with(q) || squash(k).starts_with(&squash(q)),
                "{k:?} {q:?}"
            );
        }
    }
}
