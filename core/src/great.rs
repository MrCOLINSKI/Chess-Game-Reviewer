//! Great move: the best move when the alternatives are clearly worse.
//!
//! Logistic model fitted on chess.com labels (tools/src/bin/brilliant_bench.rs `classes`,
//! fit by `ana2/great.py`-style logistic regression on that CSV). Inputs are expected points for the mover on the
//! rating-scaled curve unless noted.

/// Inputs for one best move.
pub struct Features {
    /// Expected points of the best move (rating-scaled).
    pub best: f64,
    /// Expected points of the second-best move, rating-scaled and plain (None = no second line).
    pub second: Option<(f64, f64)>,
    /// Expected points of the best move on the plain curve.
    pub best_plain: f64,
    /// Expected points before the opponent's previous move (None at ply 1).
    pub prev: Option<f64>,
    pub recapture: bool,
    pub in_check: bool,
    pub capture: bool,
    pub gives_check: bool,
    pub legal_moves: usize,
    /// Mover's material lead in pawns before the move.
    pub lead: i32,
    /// The mover's previous move was a Mistake, Blunder or Miss.
    pub prev_error: bool,
}

const INTERCEPT: f64 = -5.0220;
const WEIGHTS: [f64; 15] = [
    2.8241, -1.6910, 2.4312, 0.4040, 1.6786, -1.0361, -1.5556, -4.3759, 0.5753, -1.7689, 0.2339,
    0.3786, 0.0110, 0.8168, 1.0450,
];
pub const THRESHOLD: f64 = 0.45;

impl Features {
    pub fn vector(&self) -> [f64; 15] {
        let (s, sp) = self.second.unwrap_or((0.0, 0.0));
        let gap = self.best - s;
        let gap_plain = self.best_plain - sp;
        let b = |x: bool| f64::from(u8::from(x));
        [
            gap.clamp(0.0, 60.0) / 100.0,
            gap_plain.clamp(0.0, 60.0) / 100.0,
            b(gap >= 10.0),
            b(gap >= 20.0),
            self.best / 100.0,
            b(self.best >= 90.0),
            b(self.best < 30.0),
            b(self.recapture),
            b(self.in_check),
            b(self.capture),
            b(self.gives_check),
            (self.legal_moves.max(1) as f64).ln(),
            f64::from(self.lead.clamp(-5, 5)),
            b(self.prev_error),
            (self.best - self.prev.unwrap_or(50.0)).clamp(-30.0, 60.0) / 100.0,
        ]
    }

    pub fn probability(&self) -> f64 {
        let z = INTERCEPT
            + self
                .vector()
                .iter()
                .zip(WEIGHTS)
                .map(|(x, w)| x * w)
                .sum::<f64>();
        1.0 / (1.0 + (-z).exp())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Features {
        Features {
            best: 60.0,
            second: Some((25.0, 35.0)),
            best_plain: 58.0,
            prev: Some(55.0),
            recapture: false,
            in_check: false,
            capture: false,
            gives_check: false,
            legal_moves: 35,
            lead: 0,
            prev_error: false,
        }
    }

    #[test]
    fn only_move_is_great() {
        assert!(base().probability() >= THRESHOLD);
    }

    #[test]
    fn recapture_and_small_gap_are_not() {
        let mut f = base();
        f.recapture = true;
        f.capture = true;
        assert!(f.probability() < THRESHOLD);
        let mut f = base();
        f.second = Some((57.0, 56.0));
        assert!(f.probability() < THRESHOLD);
    }
}
