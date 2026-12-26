//! Tactics puzzles from the Lichess puzzle database (CC0).
//! One per line: `id \t fen \t uci moves \t rating \t themes`. The first move
//! is the opponent's; the solver plays every other move after it.
use crate::pgn::move_squares;
use crate::review::uci_to_move;
use shakmaty::fen::Fen;
use shakmaty::{CastlingMode, Chess, Color, Move, Position};

/// One puzzle, borrowing its text from the puzzle file.
#[derive(Clone, Debug, PartialEq)]
pub struct Puzzle<'a> {
    pub id: &'a str,
    pub fen: &'a str,
    pub moves: Vec<&'a str>,
    pub rating: u16,
    pub themes: Vec<&'a str>,
}

pub fn parse_all(text: &str) -> Vec<Puzzle<'_>> {
    text.lines().filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<Puzzle<'_>> {
    let mut f = line.split('\t');
    let (id, fen, moves, rating) = (f.next()?, f.next()?, f.next()?, f.next()?);
    Some(Puzzle {
        id,
        fen,
        moves: moves.split(' ').collect(),
        rating: rating.parse().ok()?,
        themes: f.next().unwrap_or("").split(' ').collect(),
    })
}

impl Puzzle<'_> {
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

/// The legal move from `from` to `to`; a promotion takes the piece `expected`
/// uses when it matches, else a queen.
pub fn move_between(pos: &Chess, from: u8, to: u8, expected: Option<&Move>) -> Option<Move> {
    let cands: Vec<Move> = pos
        .legal_moves()
        .into_iter()
        .filter(|m| move_squares(m) == (from, to))
        .collect();
    expected
        .filter(|e| cands.contains(e))
        .copied()
        .or_else(|| {
            cands
                .iter()
                .find(|m| m.promotion() == Some(shakmaty::Role::Queen))
                .copied()
        })
        .or_else(|| cands.first().copied())
}

/// What to say before the solver moves, and the hint, from the puzzle's themes.
pub fn coach(themes: &[&str]) -> (String, &'static str) {
    let has = |t: &str| themes.contains(&t);
    let mate_in = (1..=5).find(|n| has(&format!("mateIn{n}")));
    let prompt = match mate_in {
        Some(1) => "There\u{2019}s checkmate in one. Find it.".to_string(),
        // Lichess's "mate in 5" means five or more.
        Some(5) => "There\u{2019}s a forced checkmate. Find it.".into(),
        Some(n) => format!("There\u{2019}s checkmate in {n}. Find it."),
        None if has("hangingPiece") => "Something is left undefended. Can you win it?".into(),
        None if has("trappedPiece") => "One piece has nowhere to go. Can you win it?".into(),
        None if has("promotion") || has("advancedPawn") => {
            "A pawn is close to queening. Make it count.".into()
        }
        None if has("equality")
            || (has("defensiveMove") && !has("crushing") && !has("advantage")) =>
        {
            "You\u{2019}re under pressure. Find the best defence.".into()
        }
        None if has("crushing") => "There\u{2019}s a winning move here. Find it.".into(),
        None => "Find the best move.".into(),
    };
    const HINTS: [(&str, &str); 18] = [
        ("backRankMate", "The back rank is weak."),
        ("smotheredMate", "The king is boxed in by its own pieces."),
        ("doubleCheck", "Two pieces can give check at once."),
        ("fork", "Look for a fork: one piece attacking two."),
        (
            "skewer",
            "Look for a skewer: attack a piece with another behind it.",
        ),
        ("pin", "Something is pinned and can\u{2019}t move away."),
        ("discoveredAttack", "Move one piece to unmask another."),
        ("hangingPiece", "Look for a piece that nothing protects."),
        ("trappedPiece", "Find the piece with no safe squares."),
        ("capturingDefender", "Take out the defender first."),
        ("deflection", "Lure a defender away from its job."),
        ("attraction", "Drag a piece onto a bad square."),
        ("sacrifice", "It\u{2019}s worth giving something up here."),
        ("intermezzo", "Look for an in-between move."),
        (
            "quietMove",
            "Look for a quiet move: not every move here is a check or a capture.",
        ),
        ("promotion", "Push the pawn, or clear its path."),
        ("zugzwang", "Whatever they move next will hurt them."),
        ("defensiveMove", "Deal with the threat first."),
    ];
    let hint = HINTS
        .iter()
        .find(|(t, _)| has(t))
        .map(|(_, h)| *h)
        .unwrap_or(if mate_in.is_some() {
            "Look at every check first."
        } else {
            "Check every check, capture and threat."
        });
    (prompt, hint)
}

/// Rating points won (positive) or lost (negative) for a solve or a miss:
/// Elo against the puzzle's rating, moving faster for the first 20 puzzles.
pub fn rating_change(player: i32, puzzle: i32, solved: bool, played: u32) -> i32 {
    let k = if played < 20 { 40.0 } else { 20.0 };
    let expected = 1.0 / (1.0 + 10f64.powf((puzzle - player) as f64 / 400.0));
    let score = if solved { 1.0 } else { 0.0 };
    let d = (k * (score - expected)).round() as i32;
    if solved {
        d.max(1)
    } else {
        d.min(-1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "m0mAC\t2r5/p5qk/1p1p1Q2/3B4/8/8/PP3PPP/4R1K1 w - - 3 28\te1e7 c8c1 e7e1 c1e1\t633\tendgame mate mateIn2 short\n";

    #[test]
    fn plays_the_line() {
        let p = &parse_all(SAMPLE)[0];
        assert_eq!(p.rating, 633);
        assert!(p.themes.contains(&"mateIn2"));
        assert_eq!(p.solver(), Some(Color::Black));
        let line = p.line().unwrap();
        assert_eq!(line.len(), 4);
        assert!(line[3].0.is_checkmate());
        // ply 1 is the solver's first move, from the position after the opponent's e1e7
        let pos = &line[0].0;
        let m = move_between(pos, 58, 2, None).unwrap(); // c8 -> c1
        assert!(accepts(p, 1, pos, &m));
        let wrong = move_between(pos, 55, 63, None).unwrap(); // Kh8: legal, not the mate
        assert!(!accepts(p, 1, pos, &wrong));
    }

    #[test]
    fn coaching_and_rating() {
        let t = |s: &'static str| s.split(' ').collect::<Vec<_>>();
        assert!(coach(&t("endgame mate mateIn2 short")).0.contains("in 2"));
        assert!(coach(&t("fork middlegame")).1.contains("fork"));
        assert_eq!(coach(&t("middlegame")).0, "Find the best move.");
        assert_eq!(rating_change(800, 800, true, 50), 10);
        assert_eq!(rating_change(800, 800, false, 50), -10);
        assert!(rating_change(800, 1400, true, 50) > rating_change(800, 600, true, 50));
        assert!(rating_change(800, 600, false, 5) < rating_change(800, 600, false, 50));
    }

    /// Every bundled puzzle loads and its whole line is legal.
    #[test]
    fn bundled_puzzles_are_valid() {
        // The set is split into rating bands, each sorted by rating.
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/assets/puzzles");
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        let text: String = files
            .iter()
            .map(|f| std::fs::read_to_string(f).unwrap())
            .collect();
        let all = parse_all(&text);
        assert!(
            all.windows(2).all(|w| w[0].rating <= w[1].rating),
            "bands in rating order"
        );
        assert!(all.len() > 5000);
        for p in &all {
            let line = p.line().unwrap_or_else(|| panic!("bad puzzle {}", p.id));
            assert!(line.len() >= 2 && line.len() % 2 == 0, "{}", p.id);
        }
    }
}
