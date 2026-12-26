//! PGN parsing into a replayable list of positions.
use shakmaty::{
    fen::Fen, san::San, san::SanPlus, uci::UciMove, CastlingMode, Chess, EnPassantMode, Move,
    Position, PositionError,
};

#[derive(Debug, Clone)]
pub struct PlayedMove {
    pub san: String,
    pub uci: String,
    pub from: u8,
    pub to: u8,
    pub mv: Move,
}

#[derive(Debug, Clone)]
pub struct Game {
    pub headers: Vec<(String, String)>,
    pub mode: CastlingMode,
    /// positions[0] = start, positions[i] = after i plies.
    pub positions: Vec<Chess>,
    pub moves: Vec<PlayedMove>,
    /// Result written at the end of the movetext ("1-0", "0-1", "1/2-1/2", "*"), if any.
    pub termination: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PgnError {
    Empty,
    UnsupportedVariant(String),
    BadFen(String),
    IllegalMove {
        ply: usize,
        san: String,
        label: String,
    },
}

impl std::fmt::Display for PgnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PgnError::Empty => write!(f, "No moves found in PGN"),
            PgnError::UnsupportedVariant(v) => write!(f, "Variant \"{v}\" is not supported"),
            PgnError::BadFen(fen) => write!(f, "Invalid starting position: {fen}"),
            PgnError::IllegalMove { san, label, .. } => {
                write!(f, "Illegal or unreadable move \"{san}\" at move {label}")
            }
        }
    }
}

impl Game {
    /// Game result: the Result header, else the movetext's termination marker, else "*".
    pub fn result(&self) -> &str {
        self.known_header("Result")
            .filter(|r| *r != "*")
            .or(self.termination.as_deref())
            .unwrap_or("*")
    }

    /// It starts with more material than promotions could give (an odds game with extra
    /// queens): Stockfish won't run on such a position.
    pub fn extra_material(&self) -> bool {
        self.positions.first().is_some_and(|p| {
            let m = p.board().material();
            [m.white, m.black].iter().any(|s| {
                let extra = |n: u8, normal: u8| n.saturating_sub(normal);
                s.pawn
                    + extra(s.queen, 1)
                    + extra(s.rook, 2)
                    + extra(s.bishop, 2)
                    + extra(s.knight, 2)
                    > 8
            })
        })
    }

    pub fn header(&self, key: &str) -> Option<&str> {
        find_header(&self.headers, key)
    }

    /// A header value that is set to something real (not empty, "?" or "????.??.??").
    pub fn known_header(&self, key: &str) -> Option<&str> {
        self.header(key)
            .filter(|v| !v.chars().all(|c| matches!(c, '?' | '.' | ' ')))
    }

    pub fn fen_at(&self, ply: usize) -> String {
        Fen::from_position(&self.positions[ply], EnPassantMode::Legal).to_string()
    }
}

fn find_header<'a>(headers: &'a [(String, String)], key: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

/// One `[Key "value"]` tag pair at the start of `t`: the pair and the text after it.
/// Several can share a line (a PGN pasted with its line breaks lost).
fn tag_pair(t: &str) -> Option<((String, String), &str)> {
    let inner = t.strip_prefix('[')?.trim_start();
    let key_len = inner
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(inner.len());
    let key = &inner[..key_len];
    let rest = inner[key_len..].trim_start();
    if key.is_empty() {
        return None;
    }
    // Curly quotes come from a phone's keyboard or a word processor.
    const CURLY: [char; 3] = ['\u{201c}', '\u{201d}', '\u{201e}'];
    let (val, rest) = if let Some(q) = rest.strip_prefix(CURLY) {
        let end = q.find(['"', '\u{201c}', '\u{201d}'])?;
        let after = q[end..].trim_start_matches(['"', '\u{201c}', '\u{201d}']);
        (q[..end].to_string(), after.trim_start())
    } else if let Some(q) = rest.strip_prefix('"') {
        let mut val = String::new();
        let mut chars = q.char_indices();
        let end = loop {
            match chars.next()? {
                (_, '\\') => val.extend(chars.next().map(|(_, c)| c)),
                (i, '"') => break i,
                (_, c) => val.push(c),
            }
        };
        (val, q[end + 1..].trim_start())
    } else {
        let end = rest.find(']')?;
        (rest[..end].trim().to_string(), &rest[end..])
    };
    Some(((key.to_string(), val), rest.strip_prefix(']')?.trim_start()))
}

/// A whole line read as one header the loose way: `[Key value]` with the outer quotes
/// dropped, for values with stray quotes in them (`[Event "Club "B" final"]`).
fn loose_header(t: &str) -> Option<(String, String)> {
    let inner = t.strip_prefix('[')?.strip_suffix(']')?;
    let sp = inner.find(char::is_whitespace)?;
    if !inner.starts_with(|c: char| c.is_alphanumeric()) {
        return None;
    }
    let val = inner[sp..].trim();
    let val = val.strip_prefix('"').unwrap_or(val);
    let val = val.strip_suffix('"').unwrap_or(val).replace("\\\"", "\"");
    Some((inner[..sp].to_string(), val))
}

/// Split the first game's headers from its movetext. A header line after the
/// moves starts the next game, so only the first game of a multi-game paste is kept.
fn parse_headers(pgn: &str) -> (Vec<(String, String)>, String) {
    let pgn = pgn.strip_prefix('\u{feff}').unwrap_or(pgn);
    let mut headers = Vec::new();
    let mut body = String::new();
    let mut in_comment = false;
    for line in pgn.lines() {
        // "%" at the start of a line escapes it (PGN export format).
        if line.starts_with('%') {
            continue;
        }
        let mut t = line.trim();
        // A "[%clk ...]" line inside a wrapped {comment} is not a header.
        if !in_comment && t.starts_with('[') {
            let mut tags = Vec::new();
            while let Some((tag, rest)) = tag_pair(t) {
                tags.push(tag);
                t = rest;
            }
            // Not a well-formed pair (stray quotes in the value): the rest of the line
            // is one header.
            if let Some(tag) = loose_header(t) {
                tags.push(tag);
                t = "";
            }
            if !tags.is_empty() {
                if !body.trim().is_empty() {
                    break;
                }
                headers.extend(tags);
            }
        }
        // Braces in a header value ([Event "{x"]) don't start a comment.
        for c in t.chars() {
            match c {
                '{' => in_comment = true,
                '}' => in_comment = false,
                // The rest of the line is a comment: its braces don't count.
                ';' if !in_comment => break,
                _ => {}
            }
        }
        if !t.is_empty() {
            body.push_str(t);
            body.push('\n');
        }
    }
    (headers, body)
}

/// Tokenise movetext into SAN tokens, dropping comments, variations, NAGs,
/// move numbers and results. Stops at the first result marker outside a variation,
/// so a second game pasted without headers is left out.
pub fn san_tokens(movetext: &str) -> Vec<String> {
    scan(movetext).0
}

/// The SAN tokens and the result marker they end with, if any.
fn scan(movetext: &str) -> (Vec<String>, Option<String>) {
    let mut out = Vec::new();
    let mut depth = 0usize; // variation depth
    let mut chars = movetext.chars().peekable();
    let mut cur = String::new();
    // Adds the current token; returns the result marker if it ends the game.
    let flush = |cur: &mut String, out: &mut Vec<String>| -> Option<&'static str> {
        if cur.is_empty() {
            return None;
        }
        let tok = std::mem::take(cur);
        let (mv, result) = clean_token(&tok);
        out.extend(mv);
        result
    };
    while let Some(c) = chars.next() {
        let result = match c {
            '{' => {
                let r = flush(&mut cur, &mut out);
                for d in chars.by_ref() {
                    if d == '}' {
                        break;
                    }
                }
                r
            }
            ';' => {
                let r = flush(&mut cur, &mut out);
                for d in chars.by_ref() {
                    if d == '\n' {
                        break;
                    }
                }
                r
            }
            '(' => {
                let r = flush(&mut cur, &mut out);
                depth += 1;
                r
            }
            ')' => {
                // A stray ")" outside any variation just ends the token before it.
                let r = if depth == 0 {
                    flush(&mut cur, &mut out)
                } else {
                    cur.clear();
                    None
                };
                depth = depth.saturating_sub(1);
                r
            }
            c if c.is_whitespace() => {
                if depth == 0 {
                    flush(&mut cur, &mut out)
                } else {
                    cur.clear();
                    None
                }
            }
            _ => {
                if depth == 0 {
                    cur.push(c);
                }
                None
            }
        };
        if let Some(r) = result {
            return (out, Some(r.replace('\u{bd}', "1/2")));
        }
    }
    let r = flush(&mut cur, &mut out);
    (out, r.map(|r| r.replace('\u{bd}', "1/2")))
}

const RESULTS: [&str; 5] = ["1-0", "0-1", "1/2-1/2", "*", "\u{bd}-\u{bd}"];

/// Annotation symbols written as their own token ("\u{b1}", "+-", "=", "N" for a novelty).
fn is_glyph(t: &str) -> bool {
    t == "N"
        || t == "TN"
        || t.chars().all(|c| {
            matches!(
                c,
                '\u{b1}'
                    | '\u{2213}'
                    | '\u{2a72}'
                    | '\u{2a71}'
                    | '\u{221e}'
                    | '\u{25a1}'
                    | '\u{2a00}'
                    | '\u{2192}'
                    | '\u{2191}'
                    | '\u{21c6}'
                    | '\u{27f3}'
                    | '\u{2206}'
                    | '\u{25b3}'
                    | '\u{2295}'
                    | '\u{22a5}'
                    | '\u{2264}'
                    | '\u{2265}'
                    | '='
                    | '+'
                    | '#'
                    | '-'
                    | '/'
            )
        })
}

/// A token in plain PGN characters: moves copied from a web page or typed on a phone can
/// have long dashes ("O\u{2013}O", "1\u{2013}0"), a multiplication sign for a capture and
/// invisible marks in them.
fn plain(tok: &str) -> String {
    tok.chars()
        .filter_map(|c| match c {
            '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}' | '\u{fe0e}' | '\u{fe0f}' => None,
            '\u{2010}'..='\u{2015}' | '\u{2212}' => Some('-'),
            '\u{d7}' => Some('x'),
            c => Some(c),
        })
        .collect()
}

/// A movetext token as a move (if it holds one) and the result marker it ends the game
/// with (if any).
fn clean_token(tok: &str) -> (Option<String>, Option<&'static str>) {
    // A NAG may be glued to its move: "e4$1".
    let tok = plain(tok.split('$').next().unwrap_or(""));
    let tok = tok.as_str();
    if let Some(r) = RESULTS.iter().find(|r| **r == tok) {
        return (None, Some(r));
    }
    if tok.is_empty() || tok.eq_ignore_ascii_case("e.p.") {
        return (None, None);
    }
    // A move number without its dot ("1 e4 e5 2 Nf3"); "00" and "000" are castling.
    if tok.chars().all(|c| c.is_ascii_digit()) && !matches!(tok, "00" | "000") {
        return (None, None);
    }
    // Leading move number: "12." "12..." "12...e5" "1.e4" "12…e5". Only digits
    // followed by a dot count, so "0-0" castling is left alone.
    let t = tok.replace('\u{2026}', "...");
    let digits = t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let t = if digits > 0 && t[digits..].starts_with('.') {
        t[digits..].trim_start_matches('.')
    } else {
        &t
    };
    // A result glued to the last move: "Qxf7#1-0".
    let (t, result) = RESULTS
        .iter()
        .find_map(|r| {
            t.strip_suffix(r)
                .filter(|m| !m.is_empty())
                .map(|m| (m, Some(*r)))
        })
        .unwrap_or((t, None));
    if RESULTS.contains(&t) {
        return (None, result.or(RESULTS.iter().find(|r| **r == t).copied()));
    }
    let t = t.trim_end_matches([
        '!', '?', '\u{b1}', '\u{2213}', '\u{2a72}', '\u{2a71}', '\u{221e}', '\u{25a1}', '\u{203c}',
        '\u{2047}', '\u{2048}', '\u{2049}',
    ]);
    // En passant marked on the move itself: "exf6ep", "exf6e.p.".
    let t = t
        .strip_suffix("e.p.")
        .or_else(|| t.strip_suffix("ep"))
        .unwrap_or(t);
    if t.is_empty() || is_glyph(t) {
        return (None, result);
    }
    // "0-0" style castling
    if t.starts_with("0-0") {
        return (Some(t.replace('0', "O")), result);
    }
    (Some(t.to_string()), result)
}

/// A move written loosely, for when strict SAN fails: UCI or long algebraic
/// ("g1f3", "e2-e4", "Ng1-f3", "e7e8q"), lowercase castling, a missing "x" or "="
/// ("ed5", "e8Q") or figurine pieces. Only a single matching legal move counts.
fn lenient_move(pos: &Chess, mode: CastlingMode, tok: &str) -> Option<Move> {
    let norm = |s: &str| -> String {
        let s: String =
            s.chars()
                .filter_map(|c| match c {
                    '\u{2654}' | '\u{265a}' => Some('K'),
                    '\u{2655}' | '\u{265b}' => Some('Q'),
                    '\u{2656}' | '\u{265c}' => Some('R'),
                    '\u{2657}' | '\u{265d}' => Some('B'),
                    '\u{2658}' | '\u{265e}' => Some('N'),
                    '\u{2659}' | '\u{265f}' | 'x' | ':' | '=' | '/' | '-' | '+' | '#' | '!'
                    | '?' => None,
                    c => Some(c),
                })
                .collect();
        match s.as_str() {
            "oo" | "OO" | "00" => "OO".into(),
            "ooo" | "OOO" | "000" => "OOO".into(),
            _ => s,
        }
    };
    let want = norm(tok);
    if want.is_empty() {
        return None;
    }
    let found = matching_move(pos, mode, &want, &norm);
    // A piece letter typed in lower case ("nf3"). "b" is a pawn's file first.
    match (found, want.chars().next()) {
        (None, Some(c @ ('n' | 'b' | 'r' | 'q' | 'k'))) => {
            let upper = format!("{}{}", c.to_ascii_uppercase(), &want[1..]);
            matching_move(pos, mode, &upper, &norm)
        }
        _ => found,
    }
}

/// The single legal move one of whose written forms is `want`.
fn matching_move(
    pos: &Chess,
    mode: CastlingMode,
    want: &str,
    norm: &dyn Fn(&str) -> String,
) -> Option<Move> {
    let mut found: Option<Move> = None;
    for m in pos.legal_moves() {
        let uci = UciMove::from_move(m, mode).to_string();
        let mut forms = vec![norm(&San::from_move(pos, m).to_string()), uci.clone()];
        if let Some(from) = m.from() {
            let to = &uci[2..4];
            let promo = m.promotion().map(|r| r.upper_char().to_string());
            let promo = promo.unwrap_or_default();
            let piece = m.role().upper_char();
            let piece = if piece == 'P' {
                String::new()
            } else {
                piece.to_string()
            };
            forms.push(format!("{from}{to}{promo}"));
            forms.push(format!("{piece}{from}{to}{promo}"));
        }
        if forms.iter().any(|f| f == want) {
            if found.is_some_and(|f| f != m) {
                return None;
            }
            found = Some(m);
        }
    }
    found
}

/// Play a list of SAN tokens from `start`, recording every position.
pub fn replay<S: AsRef<str>>(
    start: Chess,
    mode: CastlingMode,
    tokens: &[S],
) -> Result<(Vec<Chess>, Vec<PlayedMove>), PgnError> {
    let mut positions = Vec::with_capacity(tokens.len() + 1);
    positions.push(start);
    let mut moves = Vec::with_capacity(tokens.len());
    for (ply, tok) in tokens.iter().enumerate() {
        let tok = tok.as_ref();
        let pos = positions.last().unwrap();
        let illegal = || PgnError::IllegalMove {
            ply,
            san: tok.to_string(),
            label: format!(
                "{}{}",
                pos.fullmoves(),
                if pos.turn() == shakmaty::Color::Black {
                    "..."
                } else {
                    ""
                }
            ),
        };
        let mv = San::from_ascii(tok.as_bytes())
            .ok()
            .and_then(|san| san.to_move(pos).ok())
            .or_else(|| lenient_move(pos, mode, tok))
            .ok_or_else(illegal)?;
        let mut next = pos.clone();
        let sanplus = SanPlus::from_move_and_play_unchecked(&mut next, mv);
        let uci = UciMove::from_move(mv, mode);
        let (from, to) = move_squares(&mv);
        moves.push(PlayedMove {
            san: sanplus.to_string(),
            uci: uci.to_string(),
            from,
            to,
            mv,
        });
        positions.push(next);
    }
    Ok((positions, moves))
}

/// Side to move before ply `ply` (0-based) of a game from the standard start.
pub fn turn_at(ply: usize) -> shakmaty::Color {
    if ply.is_multiple_of(2) {
        shakmaty::Color::White
    } else {
        shakmaty::Color::Black
    }
}

/// Move number before the move at `ply` (0-based): "3." for White, "3..." for Black.
pub fn move_number(ply: usize) -> String {
    format!(
        "{}{}",
        ply / 2 + 1,
        if ply.is_multiple_of(2) { "." } else { "..." }
    )
}

/// Squares to highlight for a move (king's destination square for castling).
pub fn move_squares(mv: &Move) -> (u8, u8) {
    let from = mv.from().map(|s| s as u8).unwrap_or(mv.to() as u8);
    let to = match mv {
        Move::Castle { king, rook } => {
            let rank = (*king as u8) / 8;
            let file = if (*rook as u8) > (*king as u8) { 6 } else { 2 };
            rank * 8 + file
        }
        _ => mv.to() as u8,
    };
    (from, to)
}

/// Number of full moves in a PGN without validating them (for list views).
pub fn move_count(pgn: &str) -> usize {
    let (_, body) = parse_headers(pgn);
    san_tokens(&body).len().div_ceil(2)
}

/// The position in `fen`, with the castling mode it needs.
pub fn start_position(fen: &Fen, mode: CastlingMode) -> Option<(Chess, CastlingMode)> {
    if let Ok(p) = fen.clone().into_position(mode) {
        return Some((p, mode));
    }
    // A side never has more than 16 pieces, odds games included; a board full of queens has
    // more legal moves than there is room for.
    let board = &fen.as_setup().board;
    if [shakmaty::Color::White, shakmaty::Color::Black]
        .iter()
        .any(|&c| board.by_color(c).count() > 16)
    {
        return None;
    }
    // Non-standard castling rights: treat as Chess960.
    if let Ok(p) = fen.clone().into_position(CastlingMode::Chess960) {
        return Some((p, CastlingMode::Chess960));
    }
    // A hand-made FEN with castling rights or an en passant square the board doesn't allow:
    // drop them, as other chess software does. Odds games (chess.com's extra queens) have
    // more material than a game can.
    let p = fen
        .clone()
        .into_position::<Chess>(mode)
        .or_else(PositionError::ignore_invalid_castling_rights)
        .or_else(PositionError::ignore_invalid_ep_square)
        .or_else(PositionError::ignore_too_much_material)
        .ok()?;
    Some((p, mode))
}

pub fn parse(pgn: &str) -> Result<Game, PgnError> {
    let (headers, body) = parse_headers(pgn);
    let hv = |k: &str| find_header(&headers, k).map(str::to_owned);
    let mut mode = match hv("Variant")
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        None | Some("") | Some("standard") | Some("chess") | Some("from position") => {
            CastlingMode::Standard
        }
        Some("chess960") | Some("chess 960") | Some("fischerandom") => CastlingMode::Chess960,
        Some(_) => {
            return Err(PgnError::UnsupportedVariant(
                hv("Variant").unwrap_or_default(),
            ))
        }
    };
    let start: Chess = match hv("FEN") {
        Some(fen) if !fen.trim().is_empty() => {
            let bad = || PgnError::BadFen(fen.clone());
            let parsed = Fen::from_ascii(fen.trim().as_bytes()).map_err(|_| bad())?;
            let (pos, found) = start_position(&parsed, mode).ok_or_else(bad)?;
            mode = found;
            pos
        }
        _ => Chess::default(),
    };
    let (tokens, termination) = scan(&body);
    if tokens.is_empty() {
        return Err(PgnError::Empty);
    }
    let (positions, moves) = replay(start, mode, &tokens)?;
    Ok(Game {
        headers,
        mode,
        positions,
        moves,
        termination,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHESSCOM: &str = r#"[Event "Live Chess"]
[Site "Chess.com"]
[White "alice"]
[Black "bob"]
[Result "1-0"]
[ECOUrl "https://www.chess.com/openings/Italian-Game"]

1. e4 {[%clk 0:09:58.1]} 1... e5 {[%clk 0:09:57]} 2. Nf3 {[%clk 0:09:55]} 2... Nc6 3. Bc4 Nd4?! 4. Nxe5 Qg5 5. Nxf7?? Qxg2 6. Rf1 Qxe4+ 7. Be2 Nf3# 0-1
"#;

    #[test]
    fn parses_chesscom_pgn() {
        let g = parse(CHESSCOM).unwrap();
        assert_eq!(g.header("White"), Some("alice"));
        assert_eq!(g.moves.len(), 14);
        assert_eq!(g.positions.len(), 15);
        assert_eq!(g.moves[0].uci, "e2e4");
        assert_eq!(g.moves[13].san, "Nf3#");
        assert!(g.positions[14].is_checkmate());
    }

    #[test]
    fn tolerant_input() {
        // byte-order mark, zero castling, glued result, e.p., ellipsis
        let g = parse("\u{feff}[White \"a\"]\n\n1. e4 e5 2. Nf3 Nc6 3. Bc4 Nf6 4. 0-0 Be7 5. d4 exd4 6. e5 d5 7. exd6 e.p. Qxd6 8. Qe2 0-0 1-0").unwrap();
        assert_eq!(g.header("White"), Some("a"));
        assert_eq!(g.moves[6].san, "O-O");
        assert_eq!(g.moves.len(), 16);
        assert_eq!(
            san_tokens("12\u{2026}e5 13. Nf3 Qxf7#1-0"),
            vec!["e5", "Nf3", "Qxf7#"]
        );
    }

    #[test]
    fn result_from_movetext() {
        assert_eq!(
            parse("1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0")
                .unwrap()
                .result(),
            "1-0"
        );
        assert_eq!(parse("1. f3 e5 2. g4 Qh4#0-1").unwrap().result(), "0-1");
        assert_eq!(
            parse("[Result \"1/2-1/2\"]\n1. e4 e5 *").unwrap().result(),
            "1/2-1/2"
        );
        assert_eq!(parse("1. e4 e5").unwrap().result(), "*");
    }

    #[test]
    fn first_of_many_games() {
        let g = parse("[White \"a\"]\n\n1. e4 e5 1-0\n\n[White \"b\"]\n\n1. d4 d5 0-1").unwrap();
        assert_eq!(g.header("White"), Some("a"));
        assert_eq!(g.moves[0].uci, "e2e4");
        assert_eq!(g.moves.len(), 2);
    }

    #[test]
    fn counts_moves() {
        assert_eq!(move_count(CHESSCOM), 7);
        assert_eq!(move_count("[A \"b\"]\n\n1. e4 e5 2. Nf3 *"), 2);
    }

    #[test]
    fn strips_variations_and_nags() {
        let t = san_tokens("1. e4 $1 (1. d4 d5 (1... Nf6)) 1... e5!? ; comment\n 2. Nf3 *");
        assert_eq!(t, vec!["e4", "e5", "Nf3"]);
        assert_eq!(san_tokens("1.e4 e5 2.0-0"), vec!["e4", "e5", "O-O"]);
        assert_eq!(san_tokens("1. e4$1 e5$2"), vec!["e4", "e5"]);
        let wrapped = parse("[White \"a\"]\n\n1. e4 {\n[%clk 0:03:00]\n} e5 2. Nf3 Nc6 *").unwrap();
        assert_eq!(wrapped.moves.len(), 4);
    }

    #[test]
    fn stops_at_the_result() {
        // Two games pasted without headers: only the first is kept, and its result.
        let g = parse("1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0\n1. d4 d5 0-1").unwrap();
        assert_eq!(g.moves.len(), 7);
        assert_eq!(g.result(), "1-0");
        let g = parse("1. f3 e5 2. g4 Qh4#0-1 1. e4 e5 1-0").unwrap();
        assert_eq!(g.moves.len(), 4);
        assert_eq!(g.termination.as_deref(), Some("0-1"));
        // A result inside a comment or variation isn't the game's.
        let g = parse("1. e4 {White wins 1-0 here} e5 (1... c5 2. Nf3 0-1) 2. Nf3").unwrap();
        assert_eq!(g.moves.len(), 3);
        assert_eq!(g.termination, None);
        assert_eq!(g.result(), "*");
        assert_eq!(
            san_tokens("1. e4 e5 \u{bd}-\u{bd} 2. Nf3"),
            vec!["e4", "e5"]
        );
    }

    #[test]
    fn stray_brackets_and_semicolons() {
        // An unbalanced ")" keeps the move before it.
        assert_eq!(san_tokens("1. e4 e5) 2. Nf3"), vec!["e4", "e5", "Nf3"]);
        // A brace in a ";" comment doesn't swallow the next game's headers or this one's.
        let g =
            parse("[White \"a\"]\n\n1. e4 ; best by test {\n1... e5 *\n\n[White \"b\"]\n\n1. d4 *")
                .unwrap();
        assert_eq!(g.header("White"), Some("a"));
        assert_eq!(g.moves.len(), 2);
        let (h, body) = parse_headers("1. e4 ; {\n[White \"b\"]\n1. d4");
        assert!(h.is_empty());
        assert!(!body.contains("d4"));
    }

    #[test]
    fn loose_notation() {
        let uci = |pgn: &str| -> Vec<String> {
            parse(pgn)
                .unwrap()
                .moves
                .iter()
                .map(|m| m.uci.clone())
                .collect()
        };
        assert_eq!(uci("1. e2e4 e7e5 2. g1f3"), ["e2e4", "e7e5", "g1f3"]);
        assert_eq!(
            uci("1. e2-e4 e7-e5 2. Ng1-f3 Nb8-c6"),
            ["e2e4", "e7e5", "g1f3", "b8c6"]
        );
        assert_eq!(uci("1. e4 d5 2. ed5"), ["e2e4", "d7d5", "e4d5"]);
        assert_eq!(uci("1. e4 d5 2. e4xd5"), ["e2e4", "d7d5", "e4d5"]);
        let g = parse("1. e4 e5 2. Nf3 Nc6 3. Bc4 Bc5 4. o-o").unwrap();
        assert_eq!(g.moves[6].san, "O-O");
        let g = parse("1. \u{2658}f3 \u{265e}f6 2. \u{2659}e4").unwrap();
        assert_eq!(g.moves[0].san, "Nf3");
        assert_eq!(g.moves[2].san, "e4");
        let promo = "[FEN \"8/4P3/8/8/8/8/k7/4K3 w - - 0 1\"]\n\n";
        assert_eq!(
            parse(&format!("{promo}1. e8Q")).unwrap().moves[0].san,
            "e8=Q"
        );
        assert_eq!(
            parse(&format!("{promo}1. e7e8q")).unwrap().moves[0].san,
            "e8=Q"
        );
        assert_eq!(
            parse(&format!("{promo}1. e7-e8=N")).unwrap().moves[0].san,
            "e8=N"
        );
        // Annotation symbols on their own or glued on are dropped.
        let t = san_tokens("1. e4 \u{b1} e5 = 2. Nf3\u{221e} +- 2... Nc6 N \u{2a72}");
        assert_eq!(t, vec!["e4", "e5", "Nf3", "Nc6"]);
        // Still strict where it matters: an illegal move is an error.
        assert!(parse("1. e2e5").is_err());
    }

    #[test]
    fn castling_squares_standard() {
        let g = parse("1. e4 e5 2. Nf3 Nc6 3. Bc4 Bc5 4. O-O").unwrap();
        let m = &g.moves[6];
        assert_eq!(m.uci, "e1g1");
        assert_eq!(
            (m.from, m.to),
            (shakmaty::Square::E1 as u8, shakmaty::Square::G1 as u8)
        );
    }

    #[test]
    fn custom_fen_start() {
        let pgn = "[SetUp \"1\"]\n[FEN \"4k3/8/8/8/8/8/4P3/4K3 w - - 0 1\"]\n\n1. e4 Kd7 *";
        let g = parse(pgn).unwrap();
        assert_eq!(g.moves.len(), 2);
        // lichess marks set-up standard games this way
        let lichess = format!("[Variant \"From Position\"]\n{pgn}");
        assert_eq!(parse(&lichess).unwrap().moves.len(), 2);
        let (h, _) = parse_headers("[Event \"a \\\"b\\\"\"]\n\n1. e4");
        assert_eq!(h[0].1, "a \"b\"");
        // A brace in a header value doesn't hide the headers after it.
        let g = parse("[Event \"Club {blitz\"]\n[White \"x\"]\n\n1. e4 *").unwrap();
        assert_eq!(g.header("White"), Some("x"));
    }

    #[test]
    fn extra_pieces() {
        let game = |fen: &str, mv: &str| parse(&format!("[FEN \"{fen}\"]\n\n1. {mv}"));
        let odds = game(
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/QNBQKBNR w Kkq - 0 1",
            "e4",
        );
        assert!(odds.unwrap().extra_material());
        let normal = game(
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "e4",
        );
        assert!(!normal.unwrap().extra_material());
        // More legal moves than the move list holds.
        let full = "KQQQQQQB/Q6Q/Q6Q/Q6Q/Q6Q/Q6Q/Q5RB/QQQQQQBk w - - 0 1";
        assert!(matches!(game(full, "Ka1"), Err(PgnError::BadFen(_))));
    }

    #[test]
    fn errors() {
        assert_eq!(parse("[White \"x\"]\n\n*").unwrap_err(), PgnError::Empty);
        assert!(matches!(
            parse("1. e4 e4").unwrap_err(),
            PgnError::IllegalMove { ply: 1, .. }
        ));
        assert!(parse("1. e4 e4")
            .unwrap_err()
            .to_string()
            .ends_with("at move 1..."));
        let e = parse("[FEN \"4k3/8/8/8/8/8/4P3/4K3 b - - 0 1\"]\n1... Kd7 2. Ke2").unwrap_err();
        assert!(e.to_string().ends_with("at move 2"), "{e}");
        assert!(matches!(
            parse("[Variant \"Crazyhouse\"]\n1. e4").unwrap_err(),
            PgnError::UnsupportedVariant(v) if v == "Crazyhouse"
        ));
        assert!(matches!(
            parse("[FEN \"garbage\"]\n1. e4").unwrap_err(),
            PgnError::BadFen(_)
        ));
    }

    #[test]
    fn headers_on_one_line() {
        // Line breaks lost in a copy: the tags and the moves share one line.
        let g = parse("[Event \"Live Chess\"] [Site \"Chess.com\"] [White \"a\"] [Result \"1-0\"] 1. e4 e5 2. Nf3 1-0").unwrap();
        assert_eq!(g.header("Site"), Some("Chess.com"));
        assert_eq!(g.header("White"), Some("a"));
        assert_eq!(g.moves.len(), 3);
        let g = parse("[Event \"x\"][White \"a ] b\"]\n1. e4 e5").unwrap();
        assert_eq!(g.header("Event"), Some("x"));
        assert_eq!(g.header("White"), Some("a ] b"));
        // Stray quotes in a value still read the old way.
        let g = parse("[Event \"Club \"B\" final\"]\n\n1. e4").unwrap();
        assert_eq!(g.header("Event"), Some("Club \"B\" final"));
        // "%" escape lines and clock tags outside braces aren't headers.
        let g = parse("% exported\n[White \"a\"]\n\n1. e4 e5").unwrap();
        assert_eq!(g.moves.len(), 2);
        let (h, _) = parse_headers("[%clk 0:03:00]\n1. e4");
        assert!(h.is_empty());
    }

    #[test]
    fn more_loose_notation() {
        let sans = |pgn: &str| -> Vec<String> {
            parse(pgn)
                .unwrap()
                .moves
                .iter()
                .map(|m| m.san.clone())
                .collect()
        };
        assert_eq!(
            sans("1. e4\u{203c} e5\u{2049} 2. Nf3\u{2047} Nc6\u{2048} \u{203c}"),
            ["e4", "e5", "Nf3", "Nc6"]
        );
        assert_eq!(
            sans("1. e4 d5 2. e5 f5 3. exf6ep"),
            ["e4", "d5", "e5", "f5", "exf6"]
        );
        assert_eq!(
            sans("1. e4 e5 2. nf3 nc6 3. bb5"),
            ["e4", "e5", "Nf3", "Nc6", "Bb5"]
        );
        // "b" is a pawn first when both read.
        assert_eq!(sans("1. b4 c5 2. bc5"), ["b4", "c5", "bxc5"]);
        assert_eq!(
            sans("[FEN \"8/P7/8/8/8/8/8/k6K w - - 0 1\"]\n\n1. a8/Q+"),
            ["a8=Q+"]
        );
    }

    #[test]
    fn typographic_characters() {
        // Curly quotes, long dashes and invisible marks, as phones and web pages write them.
        let g = parse("[White \u{201c}Ann\u{201d}]\n[Variant \u{201c}Standard\u{201d}]\n[FEN \u{201c}4k3/8/8/8/8/8/4P3/4K2R w K - 0 1\u{201d}]\n\n1. O\u{2013}O Kd7 1\u{2013}0").unwrap();
        assert_eq!(g.header("White"), Some("Ann"));
        assert_eq!(g.moves[0].san, "O-O");
        assert_eq!(g.result(), "1-0");
        let g = parse(
            "1. e4 d5 2. e4\u{d7}d5 Q\u{d7}d5\u{200b} 3. \u{2658}\u{fe0e}c3 \u{bd}\u{2013}\u{bd}",
        )
        .unwrap();
        assert_eq!(g.moves.len(), 5);
        assert_eq!(g.result(), "1/2-1/2");
        // Quotes of either kind inside the other are part of the value.
        let g = parse("[Event \"The \u{201c}Open\u{201d}\"]\n1. e4").unwrap();
        assert_eq!(g.header("Event"), Some("The \u{201c}Open\u{201d}"));
    }

    #[test]
    fn move_numbers_without_dots() {
        assert_eq!(
            san_tokens("1 e4 e5 2 Nf3 Nc6 10 00 000"),
            ["e4", "e5", "Nf3", "Nc6", "00", "000"]
        );
        assert_eq!(parse("1 f3 e5 2 g4 Qh4 # 0-1").unwrap().result(), "0-1");
    }

    #[test]
    fn lenient_fen() {
        // Castling rights and en passant squares the board can't have are dropped.
        let g = parse("[FEN \"4k3/8/8/8/8/8/4P3/4K3 w KQkq e6 0 1\"]\n1. e4 Kd7").unwrap();
        assert_eq!(g.mode, CastlingMode::Standard);
        assert_eq!(g.moves.len(), 2);
        // Odds games with extra queens.
        let g = parse("[SetUp \"1\"]\n[FEN \"rqbqkqnq/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQq - 0 1\"]\n\n1. e4 Nf6").unwrap();
        assert_eq!(g.moves.len(), 2);
        // Chess960 castling.
        let g = parse("[Variant \"Chess960\"]\n[FEN \"1r3kr1/pppppppp/8/8/8/8/PPPPPPPP/1R3KR1 w GBgb - 0 1\"]\n\n1. O-O O-O").unwrap();
        assert_eq!(g.mode, CastlingMode::Chess960);
        assert_eq!(g.moves[0].uci, "f1g1");
        assert_eq!(g.moves[1].san, "O-O");
    }
}
