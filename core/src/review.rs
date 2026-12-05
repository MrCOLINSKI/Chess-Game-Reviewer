//! Move classification and accuracy (chess.com-style game review).
use crate::book::Book;
use crate::pgn::Game;
use crate::score::Score;
use shakmaty::{san::San, uci::UciMove, Chess, Color, Move, Position, Role};

/// Engine verdict for one position (White POV).
#[derive(Debug, Clone, PartialEq)]
pub struct PosEval {
    pub score: Score,
    /// Best move in UCI notation.
    pub best: Option<String>,
    /// Score of the second-best move, if multipv 2 was available.
    pub second: Option<Score>,
}

/// Win-chance loss (percentage points) separating Excellent | Good | Inaccuracy | Mistake | Blunder.
pub const LOSS_THRESHOLDS: [u32; 4] = [2, 5, 10, 20];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    Brilliant,
    Great,
    Best,
    Excellent,
    Good,
    Book,
    Forced,
    Inaccuracy,
    Mistake,
    Miss,
    Blunder,
}

impl Class {
    pub const ALL: [Class; 11] = [
        Class::Brilliant,
        Class::Great,
        Class::Best,
        Class::Excellent,
        Class::Good,
        Class::Book,
        Class::Forced,
        Class::Inaccuracy,
        Class::Mistake,
        Class::Miss,
        Class::Blunder,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Class::Brilliant => "Brilliant",
            Class::Great => "Great",
            Class::Best => "Best",
            Class::Excellent => "Excellent",
            Class::Good => "Good",
            Class::Book => "Book",
            Class::Forced => "Forced",
            Class::Inaccuracy => "Inaccuracy",
            Class::Mistake => "Mistake",
            Class::Miss => "Miss",
            Class::Blunder => "Blunder",
        }
    }
    /// Whether the board should show an arrow to the better move.
    pub fn shows_hint(self) -> bool {
        !matches!(
            self,
            Class::Best | Class::Book | Class::Forced | Class::Brilliant | Class::Great
        )
    }

    /// Moves worth a marker on the evaluation graph.
    pub fn is_notable(self) -> bool {
        matches!(
            self,
            Class::Brilliant | Class::Great | Class::Mistake | Class::Miss | Class::Blunder
        )
    }

    /// One-line explanation for the legend, built from the same thresholds `review` uses.
    pub fn describe(self) -> String {
        let [ex, good, inacc, mist] = LOSS_THRESHOLDS;
        match self {
            Class::Brilliant => "A sound piece sacrifice".into(),
            Class::Great => "The only move that holds the position".into(),
            Class::Best => "The engine\u{2019}s top choice".into(),
            Class::Excellent => format!("Costs under {ex}% win chance"),
            Class::Good => format!("Costs {ex}\u{2013}{good}%"),
            Class::Book => "Known opening theory".into(),
            Class::Forced => "The only legal move".into(),
            Class::Inaccuracy => format!("Costs {good}\u{2013}{inacc}%"),
            Class::Mistake => format!("Costs {inacc}\u{2013}{mist}%"),
            Class::Miss => "Didn\u{2019}t punish the opponent\u{2019}s error".into(),
            Class::Blunder => format!("Costs {mist}% or more"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MoveReview {
    pub ply: usize,
    pub color: Color,
    pub san: String,
    pub class: Class,
    pub accuracy: f64,
    /// Winning chances given away (percentage points, plain curve).
    pub loss: f64,
    /// From/to squares of the engine's preferred move, for the hint arrow.
    pub best_squares: Option<(u8, u8)>,
    pub comment: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SideStats {
    pub accuracy: Option<f64>,
    pub counts: Vec<(Class, usize)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Review {
    /// moves[i] reviews ply i+1; None while engine data is missing.
    pub moves: Vec<Option<MoveReview>>,
    pub white: SideStats,
    pub black: SideStats,
}

/// Eval for positions where the game is over (no engine needed).
pub fn terminal_eval(pos: &Chess) -> Option<PosEval> {
    let score = if pos.is_checkmate() {
        Score::Mate {
            white_wins: pos.turn() == Color::Black,
            moves: 0,
        }
    } else if pos.is_stalemate() || pos.is_insufficient_material() {
        Score::Cp(0)
    } else {
        return None;
    };
    Some(PosEval {
        score,
        best: None,
        second: None,
    })
}

/// A move's accuracy (0-100) from the win chance it gave away (percentage points).
///
/// This curve and `game_accuracy` were fitted to chess.com's own accuracy on 321 chess.com
/// games from beginners to grandmasters (`tools calibrate`, Stockfish at depth 14): on games
/// held out of the fit, 4.3 points from chess.com on average with no overall bias, where the
/// lichess curve with a plain average was 14 points too high.
pub fn move_accuracy(wp_loss: f64) -> f64 {
    (250.0 * (-0.03 * wp_loss).exp() - 150.0).clamp(0.0, 100.0)
}

/// A player's accuracy over a game: the square-root mean of their moves' accuracies, which
/// weighs the mistakes more than a plain average does.
pub fn game_accuracy(moves: &[f64]) -> Option<f64> {
    if moves.is_empty() {
        return None;
    }
    let root = moves.iter().map(|a| a.max(1.0).sqrt()).sum::<f64>() / moves.len() as f64;
    Some(root * root)
}

fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 0,
    }
}

/// True when the move leaves material (net >= a minor piece) en prise.
pub fn is_sacrifice(before: &Chess, mv: &Move, after: &Chess) -> bool {
    let us = before.turn();
    let gained = mv.capture().map(value).unwrap_or(0);
    let mut worst = 0;
    for reply in after.legal_moves() {
        let Some(target) = reply.capture() else {
            continue;
        };
        if target == Role::King || target == Role::Pawn {
            continue;
        }
        let attacker = reply.role();
        let from = match reply.from() {
            Some(f) => f,
            None => continue,
        };
        let occ = after.board().occupied().without(from);
        let defended = after.board().attacks_to(reply.to(), us, occ).any();
        let net = if defended {
            value(target) - value(attacker)
        } else {
            value(target)
        };
        worst = worst.max(net);
    }
    worst - gained >= 2
}

pub fn uci_to_move(pos: &Chess, uci: &str) -> Option<Move> {
    UciMove::from_ascii(uci.as_bytes()).ok()?.to_move(pos).ok()
}

fn comment_for(class: Class, san: &str, best: Option<&str>) -> String {
    let alt = |s: &str| match best {
        Some(b) if b != san => format!("{s} Best was {b}."),
        _ => s.to_string(),
    };
    match class {
        Class::Brilliant => format!("{san} is brilliant!"),
        Class::Great => format!("{san} is a great move — the only good option."),
        Class::Best => format!("{san} is the best move."),
        Class::Excellent => alt(&format!("{san} is excellent.")),
        Class::Good => alt(&format!("{san} is good.")),
        Class::Book => format!("{san} is a book move."),
        Class::Forced => format!("{san} was forced."),
        Class::Inaccuracy => alt(&format!("{san} is an inaccuracy.")),
        Class::Mistake => alt(&format!("{san} is a mistake.")),
        Class::Miss => alt(&format!(
            "{san} is a miss: it doesn\u{2019}t punish the error."
        )),
        Class::Blunder => alt(&format!("{san} is a blunder.")),
    }
}

/// Per move: the grade it gets without the engine (Book or Forced), if any.
/// Book only applies while every move so far is theory from the standard start
/// (same rule as `Book::openings_along`).
fn engine_free_classes(game: &Game) -> Vec<Option<Class>> {
    let book = Book::get();
    let mut in_book = game.positions[0] == Chess::default();
    game.positions
        .windows(2)
        .map(|w| {
            in_book = in_book && book.contains(&w[1]);
            if in_book {
                Some(Class::Book)
            } else if w[0].legal_moves().len() == 1 {
                Some(Class::Forced)
            } else {
                None
            }
        })
        .collect()
}

/// Per position: whether a deep search can change the review. A position
/// only feeds the grades of the move into it and the move out of it, so if
/// both are graded without the engine, a rough eval will do.
pub fn needs_deep_eval(game: &Game) -> Vec<bool> {
    let free = engine_free_classes(game);
    let graded = |i: usize| free[i].is_none();
    let n = free.len();
    (0..=n)
        .map(|i| (i > 0 && graded(i - 1)) || (i < n && graded(i)))
        .collect()
}

/// Build the review from whatever evals are available (evals[i] for positions[i]).
pub fn review(game: &Game, evals: &[Option<PosEval>]) -> Review {
    let free = engine_free_classes(game);
    let n = game.moves.len();
    let mut moves: Vec<Option<MoveReview>> = Vec::with_capacity(n);
    let mut prev_class: Option<Class> = None;
    let rating = |key| {
        game.header(key)
            .and_then(|r| r.trim().parse::<u32>().ok())
            .filter(|&r| r > 0)
    };
    let (white_elo, black_elo) = (rating("WhiteElo"), rating("BlackElo"));

    #[allow(clippy::needless_range_loop)] // i indexes moves, positions and evals
    for i in 0..n {
        let before = &game.positions[i];
        let after = &game.positions[i + 1];
        let pm = &game.moves[i];
        let color = before.turn();

        let (Some(Some(eb)), Some(Some(ea))) = (evals.get(i), evals.get(i + 1)) else {
            moves.push(None);
            prev_class = None;
            continue;
        };

        // Classes use expected points scaled to the mover's rating (accuracy stays on the plain curve).
        let elo = if color == Color::White {
            white_elo
        } else {
            black_elo
        };
        let wp_before = eb.score.expected_pct_for(color, elo);
        let wp_after = ea.score.expected_pct_for(color, elo);
        let loss = (wp_before - wp_after).max(0.0);
        let plain_loss = (eb.score.win_pct_for(color) - ea.score.win_pct_for(color)).max(0.0);
        let is_best = eb.best.as_deref() == Some(pm.uci.as_str());
        let best_move = eb.best.as_deref().and_then(|u| uci_to_move(before, u));
        let best_san = best_move.map(|m| San::from_move(before, m).to_string());

        let class = if let Some(c) = free[i] {
            c
        } else {
            let [ex, good, inacc, mist] = LOSS_THRESHOLDS.map(f64::from);
            let mut c = if is_best {
                Class::Best
            } else if loss < ex {
                Class::Excellent
            } else if loss < good {
                Class::Good
            } else if loss < inacc {
                Class::Inaccuracy
            } else if loss < mist {
                Class::Mistake
            } else {
                Class::Blunder
            };

            // Miss: the opponent's error handed you a winning position and you let it go.
            // Falling into a losing position instead stays a Mistake/Blunder.
            if matches!(c, Class::Mistake | Class::Blunder)
                && matches!(prev_class, Some(Class::Mistake | Class::Blunder))
                && wp_before >= 65.0
                && wp_after >= 40.0
            {
                c = Class::Miss;
            }

            // Gap between the best and second-best move for the mover.
            let gap = eb
                .second
                .map(|s| wp_before - s.expected_pct_for(color, elo))
                .unwrap_or(0.0);
            let not_trivial = wp_before < 97.0 || gap >= 8.0;
            if loss <= 2.0 && not_trivial && wp_after >= 50.0 && is_sacrifice(before, &pm.mv, after)
            {
                c = Class::Brilliant;
            } else if is_best && wp_before < 97.0 {
                let recapture = i > 0
                    && game.moves[i - 1].mv.is_capture()
                    && pm.mv.is_capture()
                    && game.moves[i - 1].mv.to() == pm.mv.to();
                if eb.second.is_some() && gap >= 15.0 && !recapture {
                    c = Class::Great;
                }
            }
            c
        };

        let accuracy = if matches!(class, Class::Book | Class::Forced) {
            100.0
        } else {
            move_accuracy(plain_loss)
        };
        let comment = comment_for(class, &pm.san, best_san.as_deref());
        moves.push(Some(MoveReview {
            ply: i + 1,
            color,
            san: pm.san.clone(),
            class,
            accuracy,
            loss: plain_loss,
            best_squares: best_move.map(|m| crate::pgn::move_squares(&m)),
            comment,
        }));
        prev_class = Some(class);
    }

    let stats = |c: Color| {
        let mut counts = Class::ALL.map(|cl| (cl, 0usize));
        let mut accs = Vec::new();
        for m in moves.iter().flatten().filter(|m| m.color == c) {
            accs.push(m.accuracy);
            counts[Class::ALL.iter().position(|cl| *cl == m.class).unwrap_or(0)].1 += 1;
        }
        SideStats {
            accuracy: game_accuracy(&accs),
            counts: counts.to_vec(),
        }
    };
    let white = stats(Color::White);
    let black = stats(Color::Black);
    Review {
        moves,
        white,
        black,
    }
}

/// Speed of a game, from its time control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    Bullet,
    Blitz,
    Rapid,
    /// Classical and daily games.
    Slow,
}

impl Speed {
    /// chess.com / Lichess `time_class` names.
    pub fn from_class(c: &str) -> Option<Speed> {
        Some(match c {
            "bullet" | "ultraBullet" => Speed::Bullet,
            "blitz" => Speed::Blitz,
            "rapid" => Speed::Rapid,
            "classical" | "daily" | "correspondence" => Speed::Slow,
            _ => return None,
        })
    }
    /// A PGN `TimeControl` header ("180+2", "600", "1/86400"), by estimated game length.
    pub fn from_time_control(tc: &str) -> Option<Speed> {
        if tc.starts_with("1/") {
            return Some(Speed::Slow);
        }
        let mut it = tc.split('+');
        let base: f64 = it.next()?.trim().parse().ok()?;
        let inc: f64 = it.next().and_then(|i| i.trim().parse().ok()).unwrap_or(0.0);
        let secs = base + 40.0 * inc;
        Some(if secs < 180.0 {
            Speed::Bullet
        } else if secs < 480.0 {
            Speed::Blitz
        } else if secs < 1500.0 {
            Speed::Rapid
        } else {
            Speed::Slow
        })
    }
}

/// A rough rating for one side's play in this game, from how much winning chance their
/// moves and their opponent's gave away, and the game's speed. Fitted on 642 player-games
/// from chess.com (`tools calibrate`); from a single game it is off by ~600 points on
/// average and pulls towards the middle (strong players come out low, beginners high).
/// None with fewer than eight graded moves a side.
pub fn estimate_rating(r: &Review, color: Color, speed: Option<Speed>) -> Option<u32> {
    let log_loss = |c: Color| {
        let losses: Vec<f64> = r
            .moves
            .iter()
            .flatten()
            .filter(|m| m.color == c && !matches!(m.class, Class::Book | Class::Forced))
            .map(|m| m.loss)
            .collect();
        (losses.len() >= 8).then(|| (1.0 + losses.iter().sum::<f64>() / losses.len() as f64).ln())
    };
    let (me, them) = (log_loss(color)?, log_loss(!color)?);
    let speed_term = match speed {
        Some(Speed::Bullet) => 1167.3,
        Some(Speed::Blitz) => 436.3,
        Some(Speed::Rapid) => -133.3,
        Some(Speed::Slow) | None => 0.0,
    };
    let est =
        3361.0 - 1173.8 * me + 160.2 * me * me - 724.8 * them + 76.1 * them * them + speed_term;
    Some(est.clamp(100.0, 3200.0).round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgn::parse;

    fn ev(cp: i32, best: &str) -> Option<PosEval> {
        Some(PosEval {
            score: Score::Cp(cp),
            best: Some(best.into()),
            second: None,
        })
    }

    #[test]
    fn great_and_miss() {
        // Off-book start, so every move is graded by the evals below.
        let g = parse("[FEN \"4k3/8/8/8/8/8/4P3/4K3 w - - 0 1\"]\n\n1. e4 Kd7 2. Kd2 *").unwrap();
        let evals = vec![
            // e4 is the only good move: the second-best line is far worse.
            Some(PosEval {
                score: Score::Cp(0),
                best: Some("e2e4".into()),
                second: Some(Score::Cp(-300)),
            }),
            ev(0, "e8f7"),   // Kd7 blunders: +6 for White
            ev(600, "e1f2"), // Kd2 lets most of it go, but White stays better
            ev(150, "d7e6"),
        ];
        let m: Vec<_> = review(&g, &evals)
            .moves
            .into_iter()
            .map(|m| m.unwrap().class)
            .collect();
        assert_eq!(m, [Class::Great, Class::Blunder, Class::Miss]);
    }

    #[test]
    fn miss_vs_blunder() {
        let g = parse("[FEN \"4k3/8/8/8/8/8/4P3/4K3 w - - 0 1\"]\n\n1. e4 Kd7 2. Kd2 *").unwrap();
        let run = |after: i32| {
            let evals = vec![
                ev(0, "e2e4"),
                ev(0, "e8f7"),
                ev(600, "e1f2"),
                ev(after, "d7e6"),
            ];
            review(&g, &evals).moves[2].as_ref().unwrap().class
        };
        // Lets the win go but stays about level: a miss.
        assert_eq!(run(-20), Class::Miss);
        // Lets the win go and ends up losing: still a blunder.
        assert_eq!(run(-300), Class::Blunder);
    }

    #[test]
    fn expected_points_scale_with_rating() {
        let s = Score::Cp(200);
        let low = s.expected_pct_for(Color::White, Some(800));
        let mid = s.expected_pct_for(Color::White, None);
        let high = s.expected_pct_for(Color::White, Some(2400));
        assert!(low < mid && mid < high, "{low} {mid} {high}");
        assert_eq!(mid, s.win_pct_for(Color::White));
    }

    #[test]
    fn deep_eval_skips_book_positions() {
        let g = crate::pgn::parse("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Bxc6 Qh4").unwrap();
        let d = needs_deep_eval(&g);
        assert_eq!(d.len(), 9);
        assert!(!d[0] && !d[6]);
        assert!(d[7] && d[8]);
    }

    #[test]
    fn speeds_and_rating_estimate() {
        assert_eq!(Speed::from_time_control("60"), Some(Speed::Bullet));
        assert_eq!(Speed::from_time_control("180+2"), Some(Speed::Blitz));
        assert_eq!(Speed::from_time_control("600"), Some(Speed::Rapid));
        assert_eq!(Speed::from_time_control("1/86400"), Some(Speed::Slow));
        assert_eq!(Speed::from_class("blitz"), Some(Speed::Blitz));
        // Clean play is rated above sloppy play; too few moves gives no estimate.
        let side = |loss: f64, color: Color| {
            (0..10).map(move |i| {
                Some(MoveReview {
                    ply: i,
                    color,
                    san: String::new(),
                    class: Class::Good,
                    accuracy: 0.0,
                    loss,
                    best_squares: None,
                    comment: String::new(),
                })
            })
        };
        let game = |mine: f64| Review {
            moves: side(mine, Color::White)
                .chain(side(4.0, Color::Black))
                .collect(),
            ..Review::default()
        };
        let good = estimate_rating(&game(1.0), Color::White, Some(Speed::Rapid)).unwrap();
        let bad = estimate_rating(&game(12.0), Color::White, Some(Speed::Rapid)).unwrap();
        assert!(good > bad + 500, "{good} {bad}");
        let short = Review {
            moves: side(1.0, Color::White).take(3).collect(),
            ..Review::default()
        };
        assert_eq!(estimate_rating(&short, Color::White, None), None);
    }

    #[test]
    fn accuracy_curve() {
        assert!(move_accuracy(0.0) > 99.9);
        assert!(move_accuracy(100.0) == 0.0);
        assert!(move_accuracy(5.0) > 60.0 && move_accuracy(5.0) < 70.0);
        assert!(move_accuracy(20.0) == 0.0);
        // Mistakes weigh more than in a plain average, and a clean game is 100.
        assert_eq!(game_accuracy(&[100.0, 100.0]), Some(100.0));
        let g = game_accuracy(&[100.0, 0.0]).unwrap();
        assert!(g < 50.0 && g > 20.0, "{g}");
        assert_eq!(game_accuracy(&[]), None);
    }

    #[test]
    fn book_then_blunder() {
        // 1. e4 e5 2. Qh5 Ke7?? (Ke7 loses to Qxe5#)
        let g = parse("1. e4 e5 2. Qh5 Ke7 3. Qxe5#").unwrap();
        let mut evals = vec![
            ev(20, "e2e4"),
            ev(30, "e7e5"),
            ev(25, "g1f3"),
            ev(-20, "b8c6"),
        ];
        evals.push(Some(PosEval {
            score: Score::Mate {
                white_wins: true,
                moves: 1,
            },
            best: Some("h5e5".into()),
            second: None,
        }));
        evals.push(terminal_eval(&g.positions[5]));
        let r = review(&g, &evals);
        let m: Vec<_> = r.moves.iter().map(|m| m.as_ref().unwrap().class).collect();
        assert_eq!(m[0], Class::Book);
        assert_eq!(m[1], Class::Book);
        assert_eq!(m[3], Class::Blunder);
        assert_eq!(m[4], Class::Best);
        assert!(r.moves[3]
            .as_ref()
            .unwrap()
            .comment
            .contains("Best was Nc6"));
        assert!(r.black.accuracy.unwrap() < r.white.accuracy.unwrap());
    }

    #[test]
    fn mating_queen_sac_is_brilliant() {
        // Opera game finish: 16. Qb8+! Nxb8 17. Rd8#
        let g = parse("1. e4 e5 2. Nf3 d6 3. d4 Bg4 4. dxe5 Bxf3 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7 8. Nc3 c6 9. Bg5 b5 10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8 13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7 16. Qb8+ Nxb8 17. Rd8#").unwrap();
        let n = g.positions.len();
        let mut evals: Vec<Option<PosEval>> = vec![None; n];
        let mate = |moves, best: &str, second| {
            Some(PosEval {
                score: Score::Mate {
                    white_wins: true,
                    moves,
                },
                best: Some(best.into()),
                second,
            })
        };
        evals[30] = mate(2, "b3b8", Some(Score::Cp(450)));
        evals[31] = mate(1, "c6b8", None);
        let r = review(&g, &evals);
        assert_eq!(r.moves[30].as_ref().unwrap().class, Class::Brilliant);
    }

    #[test]
    fn partial_evals_are_none() {
        let g = parse("1. e4 e5").unwrap();
        let r = review(&g, &[ev(20, "e2e4"), None, None]);
        assert!(r.moves.iter().all(|m| m.is_none()));
        assert_eq!(r.white.accuracy, None);
    }

    #[test]
    fn terminal_positions() {
        let g = parse("1. f3 e5 2. g4 Qh4#").unwrap();
        assert_eq!(
            terminal_eval(&g.positions[4]).unwrap().score,
            Score::Mate {
                white_wins: false,
                moves: 0
            }
        );
        assert!(terminal_eval(&g.positions[0]).is_none());
    }

    #[test]
    fn detects_sacrifice() {
        // White plays Bxf7+?! style: bishop can be taken by king, undefended.
        let g = parse("1. e4 e5 2. Bc4 Nc6 3. Bxf7+").unwrap();
        // gains a pawn, gives up the bishop: net 3 - 1 = 2
        assert!(is_sacrifice(
            &g.positions[4],
            &g.moves[4].mv,
            &g.positions[5]
        ));
        // a defended pawn trade is not
        let g = parse("1. e4 d5 2. exd5").unwrap();
        assert!(!is_sacrifice(
            &g.positions[2],
            &g.moves[2].mv,
            &g.positions[3]
        ));
    }

    #[test]
    fn queen_hang_is_sacrifice() {
        let g = parse("1. e4 e5 2. Qh5 Nc6 3. Qxf7+").unwrap();
        // Queen takes f7, king recaptures, queen undefended: net 9 - 1 = 8
        assert!(is_sacrifice(
            &g.positions[4],
            &g.moves[4].mv,
            &g.positions[5]
        ));
        // Plain developing move isn't
        assert!(!is_sacrifice(
            &g.positions[0],
            &g.moves[0].mv,
            &g.positions[1]
        ));
    }
}
