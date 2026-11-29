//! Tactics puzzles from the Lichess puzzle database (CC0).
//! One per line: `id \t fen \t uci moves \t rating \t themes`. The first move
//! is the opponent's; the solver plays every other move after it.
use crate::pgn::move_squares;
use crate::review::uci_to_move;
use shakmaty::fen::Fen;
use shakmaty::{CastlingMode, Chess, Color, Move, Position};

#[derive(Clone, Debug, PartialEq)]
pub struct Puzzle {
    pub id: String,
    pub fen: String,
    pub moves: Vec<String>,
    pub rating: u16,
    pub themes: Vec<String>,
}

pub fn parse_all(text: &str) -> Vec<Puzzle> {
    text.lines().filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<Puzzle> {
    let mut f = line.split('\t');
    let (id, fen, moves, rating) = (f.next()?, f.next()?, f.next()?, f.next()?);
    Some(Puzzle {
        id: id.into(),
        fen: fen.into(),
        moves: moves.split(' ').map(String::from).collect(),
        rating: rating.parse().ok()?,
        themes: f
            .next()
            .unwrap_or("")
            .split(' ')
            .map(String::from)
            .collect(),
    })
}

impl Puzzle {
    /// Position before the opponent's first move.
    pub fn initial(&self) -> Option<Chess> {
        self.fen
            .parse::<Fen>()
            .ok()?
            .into_position(CastlingMode::Standard)
            .ok()
    }

    /// Positions after each move of the line: `[0]` is the puzzle start (after the
    /// opponent's first move), the last is the solved position.
    pub fn line(&self) -> Option<Vec<(Chess, Move)>> {
        let mut pos = self.initial()?;
        self.moves
            .iter()
            .map(|u| {
                let m = uci_to_move(&pos, u)?;
                pos = pos.clone().play(m).ok()?;
                Some((pos.clone(), m))
            })
            .collect()
    }

    /// The side the solver plays.
    pub fn solver(&self) -> Option<Color> {
        Some(!self.initial()?.turn())
    }

    pub fn has_theme(&self, t: &str) -> bool {
        self.themes.iter().any(|x| x == t)
    }
}

/// Whether `played` solves step `ply` (an index into `moves`, always a solver move)
/// from `pos`: the expected move, or any move that mates (Lichess accepts those too).
pub fn accepts(p: &Puzzle, ply: usize, pos: &Chess, played: &Move) -> bool {
    let expected = p.moves.get(ply).and_then(|u| uci_to_move(pos, u));
    expected.as_ref() == Some(played)
        || pos
            .clone()
            .play(*played)
            .is_ok_and(|after| after.is_checkmate())
}

/// The legal move from `from` to `to`; a promotion takes the piece the
/// solution uses, else a queen.
pub fn move_between(p: &Puzzle, ply: usize, pos: &Chess, from: u8, to: u8) -> Option<Move> {
    let expected = p.moves.get(ply).and_then(|u| uci_to_move(pos, u));
    let cands: Vec<Move> = pos
        .legal_moves()
        .into_iter()
        .filter(|m| move_squares(m) == (from, to))
        .collect();
    expected
        .filter(|e| cands.contains(e))
        .or_else(|| {
            cands
                .iter()
                .find(|m| m.promotion() == Some(shakmaty::Role::Queen))
                .cloned()
        })
        .or_else(|| cands.first().cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "m0mAC\t2r5/p5qk/1p1p1Q2/3B4/8/8/PP3PPP/4R1K1 w - - 3 28\te1e7 c8c1 e7e1 c1e1\t633\tendgame mate mateIn2 short\n";

    #[test]
    fn plays_the_line() {
        let p = &parse_all(SAMPLE)[0];
        assert_eq!(p.rating, 633);
        assert!(p.has_theme("mateIn2"));
        assert_eq!(p.solver(), Some(Color::Black));
        let line = p.line().unwrap();
        assert_eq!(line.len(), 4);
        assert!(line[3].0.is_checkmate());
        // ply 1 is the solver's first move, from the position after the opponent's e1e7
        let pos = &line[0].0;
        let m = move_between(p, 1, pos, 58, 2).unwrap(); // c8 -> c1
        assert!(accepts(p, 1, pos, &m));
        let wrong = move_between(p, 1, pos, 55, 63).unwrap(); // Kh8: legal, not the mate
        assert!(!accepts(p, 1, pos, &wrong));
    }

    /// Every bundled puzzle loads and its whole line is legal.
    #[test]
    fn bundled_puzzles_are_valid() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../web/assets/puzzles.tsv"
        ))
        .unwrap();
        let all = parse_all(&text);
        assert!(all.len() > 5000);
        for p in &all {
            let line = p.line().unwrap_or_else(|| panic!("bad puzzle {}", p.id));
            assert!(line.len() >= 2 && line.len() % 2 == 0, "{}", p.id);
        }
    }
}
