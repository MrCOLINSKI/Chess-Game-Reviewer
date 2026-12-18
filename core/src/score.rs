use shakmaty::Color;

/// Engine score, always from White's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Score {
    /// Centipawns, positive = White better.
    Cp(i32),
    /// Forced mate. `moves == 0` means the side to move is already checkmated.
    Mate { white_wins: bool, moves: u32 },
}

/// Winning chances in percent for the side an eval of `cp` favours: the lichess curve,
/// made steeper by `scale` (1.0 is the plain curve).
fn win_curve(cp: i32, scale: f64) -> f64 {
    let cp = cp.clamp(-1000, 1000) as f64;
    50.0 + 50.0 * (2.0 / (1.0 + (-0.00368208 * scale * cp).exp()) - 1.0)
}

/// Steepness of the expected-points curve for a player rating, fitted to chess.com's own
/// labels (tools/src/bin/brilliant_bench.rs `classes`): about 0.75-0.8 around 800,
/// the plain curve at 1500, and 2.7 for 2400+ (flat from there up to 3200).
pub fn rating_scale(r: u32) -> f64 {
    let r = r as f64;
    if r <= 1500.0 {
        (0.6 + 0.4 * r / 1500.0).max(0.75)
    } else {
        (1.0 + (r - 1500.0) * 1.7 / 900.0).min(2.7)
    }
}

impl Score {
    /// Convert a side-to-move relative UCI score into White POV.
    pub fn from_uci(raw: RawScore, turn: Color) -> Score {
        let flip = turn == Color::Black;
        match raw {
            RawScore::Cp(cp) => Score::Cp(if flip { -cp } else { cp }),
            RawScore::Mate(n) => {
                // n > 0: side to move mates. n <= 0: side to move gets mated.
                let stm_wins = n > 0;
                let white_wins = stm_wins != flip;
                Score::Mate {
                    white_wins,
                    moves: n.unsigned_abs(),
                }
            }
        }
    }

    /// Winning chances for White in percent (0..=100), lichess model.
    pub fn white_win_pct(self) -> f64 {
        match self {
            Score::Cp(cp) => win_curve(cp, 1.0),
            Score::Mate { white_wins, .. } => {
                if white_wins {
                    100.0
                } else {
                    0.0
                }
            }
        }
    }

    /// Expected points for `color` in percent, scaled to the player's rating: a stronger player
    /// converts the same advantage more reliably, so a given eval swing costs them more.
    /// 1500 (or no rating) is the plain lichess curve.
    pub fn expected_pct_for(self, color: Color, rating: Option<u32>) -> f64 {
        let w = match self {
            Score::Cp(cp) => win_curve(cp, rating.map_or(1.0, rating_scale)),
            Score::Mate { .. } => self.white_win_pct(),
        };
        if color == Color::White {
            w
        } else {
            100.0 - w
        }
    }

    pub fn win_pct_for(self, color: Color) -> f64 {
        let w = self.white_win_pct();
        if color == Color::White {
            w
        } else {
            100.0 - w
        }
    }

    /// Short label like "+1.3", "-0.4", "M3", "-M2", "1-0".
    pub fn label(self) -> String {
        match self {
            Score::Cp(cp) => {
                let p = cp as f64 / 100.0;
                if p.abs() < 0.05 {
                    "0.0".into()
                } else {
                    format!("{:+.1}", p)
                }
            }
            Score::Mate {
                white_wins,
                moves: 0,
            } => {
                if white_wins {
                    "1-0".into()
                } else {
                    "0-1".into()
                }
            }
            Score::Mate { white_wins, moves } => {
                if white_wins {
                    format!("M{moves}")
                } else {
                    format!("-M{moves}")
                }
            }
        }
    }
}

/// Score as reported by UCI (relative to side to move).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawScore {
    Cp(i32),
    Mate(i32),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flips_for_black() {
        assert_eq!(
            Score::from_uci(RawScore::Cp(50), Color::Black),
            Score::Cp(-50)
        );
        assert_eq!(
            Score::from_uci(RawScore::Mate(2), Color::Black),
            Score::Mate {
                white_wins: false,
                moves: 2
            }
        );
        assert_eq!(
            Score::from_uci(RawScore::Mate(-3), Color::Black),
            Score::Mate {
                white_wins: true,
                moves: 3
            }
        );
        assert_eq!(
            Score::from_uci(RawScore::Mate(0), Color::White),
            Score::Mate {
                white_wins: false,
                moves: 0
            }
        );
    }

    #[test]
    fn win_pct_bounds() {
        assert!((Score::Cp(0).white_win_pct() - 50.0).abs() < 1e-9);
        assert!(Score::Cp(300).white_win_pct() > 70.0);
        assert!(Score::Cp(-300).white_win_pct() < 30.0);
        assert_eq!(
            Score::Mate {
                white_wins: true,
                moves: 1
            }
            .white_win_pct(),
            100.0
        );
        assert!(!Score::Cp(i32::MAX).white_win_pct().is_nan());
        assert_eq!(
            Score::Cp(20).win_pct_for(Color::Black),
            100.0 - Score::Cp(20).white_win_pct()
        );
    }

    #[test]
    fn labels() {
        assert_eq!(Score::Cp(134).label(), "+1.3");
        assert_eq!(Score::Cp(-40).label(), "-0.4");
        assert_eq!(Score::Cp(2).label(), "0.0");
        assert_eq!(
            Score::Mate {
                white_wins: false,
                moves: 2
            }
            .label(),
            "-M2"
        );
        assert_eq!(
            Score::Mate {
                white_wins: true,
                moves: 0
            }
            .label(),
            "1-0"
        );
    }
}
