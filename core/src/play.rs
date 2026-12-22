//! A game played against the engine: when it's over, and its PGN for the review.
use shakmaty::{fen::Fen, Chess, Color, EnPassantMode, Move, Position, Role};

/// How a game ended: the PGN result and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ending {
    pub result: &'static str,
    pub reason: &'static str,
}

/// The position without the move counters, for spotting repetitions.
fn key(pos: &Chess) -> String {
    let fen = Fen::from_position(pos, EnPassantMode::Legal).to_string();
    fen.rsplitn(3, ' ').nth(2).unwrap_or(&fen).to_string()
}

/// Whether the game that went through `positions` (first to last) is over.
pub fn ending(positions: &[Chess]) -> Option<Ending> {
    let pos = positions.last()?;
    let win = |c: Color| if c == Color::White { "1-0" } else { "0-1" };
    if pos.is_checkmate() {
        return Some(Ending {
            result: win(!pos.turn()),
            reason: "checkmate",
        });
    }
    let draw = |reason| {
        Some(Ending {
            result: "1/2-1/2",
            reason,
        })
    };
    if pos.is_stalemate() {
        return draw("stalemate");
    }
    if pos.is_insufficient_material() {
        return draw("insufficient material");
    }
    if pos.halfmoves() >= 100 {
        return draw("the 50-move rule");
    }
    let k = key(pos);
    // Only positions since the last capture or pawn move can repeat.
    let since = pos.halfmoves() as usize + 1;
    if positions
        .iter()
        .rev()
        .take(since)
        .filter(|p| key(p) == k)
        .count()
        >= 3
    {
        return draw("threefold repetition");
    }
    None
}

/// The pieces `by` has taken, pawns first, and how many points they're ahead by (0 if not).
pub fn taken(positions: &[Chess], moves: &[Move], by: Color) -> (Vec<Role>, i32) {
    let mut roles: Vec<Role> = positions
        .iter()
        .zip(moves)
        .filter(|(p, _)| p.turn() == by)
        .filter_map(|(_, m)| m.capture())
        .collect();
    roles.sort();
    let lead = positions.last().map_or(0, |p| {
        crate::brilliant::material(p, by) - crate::brilliant::material(p, !by)
    });
    (roles, lead.max(0))
}

/// PGN text: `headers` in order, then the moves and the result.
pub fn to_pgn(headers: &[(&str, String)], sans: &[String], result: &str) -> String {
    let mut out = String::new();
    for (k, v) in headers {
        out.push_str(&format!("[{k} \"{}\"]\n", v.replace(['"', '\\'], "")));
    }
    out.push('\n');
    let mut line = String::new();
    for (i, san) in sans.iter().enumerate() {
        let tok = if i % 2 == 0 {
            format!("{}. {san}", i / 2 + 1)
        } else {
            san.clone()
        };
        if !line.is_empty() && line.len() + tok.len() + 1 > 79 {
            out.push_str(&line);
            out.push('\n');
            line.clear();
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&tok);
    }
    if !line.is_empty() && line.len() + result.len() + 1 > 79 {
        out.push_str(&line);
        out.push('\n');
        line.clear();
    }
    if !line.is_empty() {
        line.push(' ');
    }
    line.push_str(result);
    out.push_str(&line);
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::san::San;

    fn play(sans: &[&str]) -> (Vec<Chess>, Vec<String>) {
        let mut ps = vec![Chess::default()];
        for s in sans {
            let p = ps.last().unwrap().clone();
            let m = San::from_ascii(s.as_bytes()).unwrap().to_move(&p).unwrap();
            ps.push(p.play(m).unwrap());
        }
        (ps, sans.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn endings() {
        let (ps, _) = play(&["f3", "e5", "g4", "Qh4#"]);
        assert_eq!(ending(&ps).unwrap().result, "0-1");
        assert_eq!(ending(&ps[..3]), None);
        let (ps, _) = play(&["Nf3", "Nf6", "Ng1", "Ng8", "Nf3", "Nf6", "Ng1", "Ng8"]);
        assert_eq!(ending(&ps).unwrap().reason, "threefold repetition");
        assert_eq!(ending(&ps[..8]), None);
        let bare: Chess = Fen::from_ascii(b"8/8/8/4k3/8/8/8/4K3 w - - 0 1")
            .unwrap()
            .into_position(shakmaty::CastlingMode::Standard)
            .unwrap();
        let e = ending(&[bare]).unwrap();
        assert_eq!(
            format!("Draw by {}.", e.reason),
            "Draw by insufficient material."
        );
    }

    #[test]
    fn taken_pieces() {
        let mut ps = vec![Chess::default()];
        let mut ms = Vec::new();
        for s in ["e4", "d5", "exd5", "Qxd5", "Nc3", "Qxg2", "Bxg2"] {
            let p = ps.last().unwrap().clone();
            let m = San::from_ascii(s.as_bytes()).unwrap().to_move(&p).unwrap();
            ps.push(p.play(m).unwrap());
            ms.push(m);
        }
        assert_eq!(
            taken(&ps, &ms, Color::White),
            (vec![Role::Pawn, Role::Queen], 8)
        );
        assert_eq!(
            taken(&ps, &ms, Color::Black),
            (vec![Role::Pawn, Role::Pawn], 0)
        );
    }

    #[test]
    fn pgn_round_trips() {
        let (_, sans) = play(&["f3", "e5", "g4", "Qh4#"]);
        let text = to_pgn(
            &[("White", "You".into()), ("Black", "Stockfish \"x\"".into())],
            &sans,
            "0-1",
        );
        assert!(text.contains("[Black \"Stockfish x\"]"));
        assert!(text.ends_with("1. f3 e5 2. g4 Qh4# 0-1\n"));
        let g = crate::pgn::parse(&text).unwrap();
        assert_eq!(g.result(), "0-1");
        assert_eq!(g.moves.len(), 4);
    }
}
