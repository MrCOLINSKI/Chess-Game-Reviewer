//! "Retry your mistakes": the positions of a reviewed game where a player went wrong, and
//! whether another try finds a good enough move.
use crate::review::{mate_slip, Class, Review, LOSS_THRESHOLDS};
use crate::score::Score;
use shakmaty::Color;

/// Grades worth a second try.
pub fn worth_retrying(c: Class) -> bool {
    matches!(c, Class::Mistake | Class::Miss | Class::Blunder)
}

/// Plies (1-based: the move that went wrong is `game.moves[ply - 1]`, played from
/// `game.positions[ply - 1]`) where `side` (both when None) made a mistake, a miss or a blunder.
pub fn mistakes(review: &Review, side: Option<Color>) -> Vec<usize> {
    review
        .moves
        .iter()
        .flatten()
        .filter(|m| worth_retrying(m.class) && side.is_none_or(|s| s == m.color))
        .map(|m| m.ply)
        .collect()
}

/// How a retried move compares with the engine's best: the win chance it gives up.
pub fn loss(best: Score, after: Score, mover: Color) -> f64 {
    (best.win_pct_for(mover) - after.win_pct_for(mover)).max(0.0)
}

/// A retried move counts when it gives up no more than a "Good" move would, and neither
/// allows a quick mate nor lets one go.
pub fn good_enough(best: Score, after: Score, mover: Color) -> bool {
    loss(best, after, mover) <= LOSS_THRESHOLDS[1] as f64
        && !mate_slip(best, after, mover).is_some_and(worth_retrying)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{MoveReview, SideStats};

    fn mv(ply: usize, color: Color, class: Class) -> Option<MoveReview> {
        Some(MoveReview {
            ply,
            color,
            san: "e4".into(),
            class,
            accuracy: 50.0,
            best_squares: None,
            comment: String::new(),
        })
    }

    #[test]
    fn picks_the_side_and_the_bad_grades() {
        let r = Review {
            moves: vec![
                mv(1, Color::White, Class::Book),
                mv(2, Color::Black, Class::Blunder),
                mv(3, Color::White, Class::Mistake),
                None,
                mv(5, Color::White, Class::Inaccuracy),
                mv(6, Color::Black, Class::Miss),
            ],
            white: SideStats::default(),
            black: SideStats::default(),
        };
        assert_eq!(mistakes(&r, Some(Color::White)), vec![3]);
        assert_eq!(mistakes(&r, Some(Color::Black)), vec![2, 6]);
        assert_eq!(mistakes(&r, None), vec![2, 3, 6]);
    }

    #[test]
    fn judges_by_win_chance() {
        let best = Score::Cp(150);
        assert!(good_enough(best, Score::Cp(150), Color::White));
        assert!(good_enough(best, Score::Cp(120), Color::White));
        assert!(!good_enough(best, Score::Cp(-200), Color::White));
        // Still winning, but the mate in 2 is gone.
        let mate = Score::Mate {
            white_wins: true,
            moves: 2,
        };
        assert!(!good_enough(mate, Score::Cp(1200), Color::White));
        // Black: the same scores are from White's side, so a higher score is worse.
        assert!(!good_enough(Score::Cp(-150), Score::Cp(200), Color::Black));
        assert!(good_enough(Score::Cp(-150), Score::Cp(-160), Color::Black));
    }
}
