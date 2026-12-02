//! PGN parsing into a replayable list of positions.
use shakmaty::{
    fen::Fen, san::San, san::SanPlus, uci::UciMove, CastlingMode, Chess, EnPassantMode, Move,
    Position,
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

/// Split the first game's headers from its movetext. A header line after the
/// moves starts the next game, so only the first game of a multi-game paste is kept.
fn parse_headers(pgn: &str) -> (Vec<(String, String)>, String) {
    let pgn = pgn.strip_prefix('\u{feff}').unwrap_or(pgn);
    let mut headers = Vec::new();
    let mut body = String::new();
    let mut in_comment = false;
    for line in pgn.lines() {
        let t = line.trim();
        // A "[%clk ...]" line inside a wrapped {comment} is not a header.
        let is_header = !in_comment && t.starts_with('[') && t.ends_with(']');
        // Braces in a header value ([Event "{x"]) don't start a comment.
        if !is_header {
            for c in t.chars() {
                match c {
                    '{' => in_comment = true,
                    '}' => in_comment = false,
                    _ => {}
                }
            }
        }
        if is_header && !body.trim().is_empty() {
            break;
        }
        if is_header {
            let inner = &t[1..t.len() - 1];
            if let Some(sp) = inner.find(char::is_whitespace) {
                let key = inner[..sp].to_string();
                let val = inner[sp..].trim();
                let val = val.strip_prefix('"').unwrap_or(val);
                let val = val.strip_suffix('"').unwrap_or(val).replace("\\\"", "\"");
                headers.push((key, val));
            }
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    (headers, body)
}

/// Tokenise movetext into SAN tokens, dropping comments, variations, NAGs,
/// move numbers and results.
pub fn san_tokens(movetext: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize; // variation depth
    let mut chars = movetext.chars().peekable();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if !cur.is_empty() {
            let tok = std::mem::take(cur);
            if let Some(t) = clean_token(&tok) {
                out.push(t);
            }
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                flush(&mut cur, &mut out);
                for d in chars.by_ref() {
                    if d == '}' {
                        break;
                    }
                }
            }
            ';' => {
                flush(&mut cur, &mut out);
                for d in chars.by_ref() {
                    if d == '\n' {
                        break;
                    }
                }
            }
            '(' => {
                flush(&mut cur, &mut out);
                depth += 1;
            }
            ')' => {
                cur.clear();
                depth = depth.saturating_sub(1);
            }
            c if c.is_whitespace() => {
                if depth == 0 {
                    flush(&mut cur, &mut out);
                } else {
                    cur.clear();
                }
            }
            _ => {
                if depth == 0 {
                    cur.push(c);
                }
            }
        }
    }
    flush(&mut cur, &mut out);
    out
}

const RESULTS: [&str; 5] = ["1-0", "0-1", "1/2-1/2", "*", "½-½"];

fn clean_token(tok: &str) -> Option<String> {
    // A NAG may be glued to its move: "e4$1".
    let tok = tok.split('$').next().unwrap_or("");
    if tok.is_empty() || RESULTS.contains(&tok) || tok.eq_ignore_ascii_case("e.p.") {
        return None;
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
    let t = RESULTS
        .iter()
        .find_map(|r| t.strip_suffix(r).filter(|m| !m.is_empty()))
        .unwrap_or(t);
    let t = t.trim_end_matches(['!', '?']);
    if t.is_empty() {
        return None;
    }
    // "0-0" style castling
    if t.starts_with("0-0") {
        return Some(t.replace('0', "O"));
    }
    Some(t.to_string())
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
        let san: San = San::from_ascii(tok.as_bytes()).map_err(|_| illegal())?;
        let mv = san.to_move(pos).map_err(|_| illegal())?;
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
        Some(other) => return Err(PgnError::UnsupportedVariant(other.to_string())),
    };
    let start: Chess = match hv("FEN") {
        Some(fen) if !fen.trim().is_empty() => {
            let parsed = Fen::from_ascii(fen.trim().as_bytes())
                .map_err(|_| PgnError::BadFen(fen.clone()))?;
            match parsed.clone().into_position(mode) {
                Ok(p) => p,
                Err(_) => {
                    // Non-standard castling rights: treat as Chess960.
                    mode = CastlingMode::Chess960;
                    parsed
                        .into_position(mode)
                        .map_err(|_| PgnError::BadFen(fen.clone()))?
                }
            }
        }
        _ => Chess::default(),
    };
    let tokens = san_tokens(&body);
    if tokens.is_empty() {
        return Err(PgnError::Empty);
    }
    let (positions, moves) = replay(start, mode, &tokens)?;
    // The last result marker in the movetext ("... Qxf7# 1-0" or glued "Qxf7#1-0").
    let termination = body
        .split_whitespace()
        .rev()
        .find_map(|t| RESULTS.iter().find(|r| t.ends_with(*r)))
        .map(|r| r.replace('½', "1/2"));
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
            PgnError::UnsupportedVariant(_)
        ));
        assert!(matches!(
            parse("[FEN \"garbage\"]\n1. e4").unwrap_err(),
            PgnError::BadFen(_)
        ));
    }
}
