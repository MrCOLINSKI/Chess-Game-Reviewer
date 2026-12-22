//! Move classification and accuracy (chess.com-style game review).
use crate::book::Book;
use crate::pgn::Game;
use crate::score::Score;
use shakmaty::{san::SanPlus, uci::UciMove, Chess, Color, EnPassantMode, Move, Position};

/// Engine verdict for one position (White POV).
#[derive(Debug, Clone, PartialEq)]
pub struct PosEval {
    pub score: Score,
    /// Best move in UCI notation.
    pub best: Option<String>,
    /// Score of the second-best move, if multipv 2 was available.
    pub second: Option<Score>,
}

/// Plain-curve loss below which a move counts as Best (fitted, see brilliant_bench `classes`).
pub const BEST_SLACK: f64 = 0.3;

/// Win-chance loss (percentage points) separating Excellent | Good | Inaccuracy | Mistake | Blunder.
/// Fitted with `rating_scale` to chess.com's labels at ~800 and 2400+ (`brilliant_bench classes`).
pub const LOSS_THRESHOLDS: [u32; 4] = [3, 6, 12, 25];

/// Expected points the opponent's error must leave the mover for a Miss: about level or
/// better (fitted, see brilliant_bench `classes`).
const MISS_MIN_BEFORE: f64 = 40.0;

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
            Class::Miss => "Didn\u{2019}t punish an error, or let a forced mate go".into(),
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

/// Same position for the repetition rule: pieces, side to move, castling rights and a
/// capturable en passant square.
fn same_position(a: &Chess, b: &Chess) -> bool {
    a.board() == b.board()
        && a.turn() == b.turn()
        && a.castles().castling_rights() == b.castles().castling_rights()
        && a.ep_square(EnPassantMode::Legal) == b.ep_square(EnPassantMode::Legal)
}

/// Eval for `game.positions[ply]` when no engine is needed: mate, stalemate, insufficient
/// material, or a game that ends on a draw the player could claim (threefold repetition or
/// the 50-move rule) and wasn't won some other way. Only the final position counts as a
/// claimed draw: a game that played on past a repetition didn't take it.
pub fn game_eval(game: &Game, ply: usize) -> Option<PosEval> {
    let pos = game.positions.get(ply)?;
    if let Some(t) = terminal_eval(pos) {
        return Some(t);
    }
    // The Result header counts too: some exports leave the marker off the movetext.
    let decisive = matches!(game.result(), "1-0" | "0-1");
    if ply + 1 != game.positions.len() || decisive {
        return None;
    }
    // Positions can only repeat since the last capture or pawn move.
    let back = (pos.halfmoves() as usize).min(ply);
    let seen = game.positions[ply - back..=ply]
        .iter()
        .filter(|p| same_position(p, pos))
        .count();
    (seen >= 3 || pos.halfmoves() >= 100).then_some(PosEval {
        score: Score::Cp(0),
        best: None,
        second: None,
    })
}

/// A move's accuracy (0-100) from the win chance it gave away (percentage points).
///
/// This curve and `game_accuracy` were fitted to chess.com's own accuracy on 554 of its games,
/// beginners to grandmasters (`tools calibrate`, Stockfish at depth 14). On games held out of
/// the fit they are 4.0 points from it on average with no overall bias; the lichess curve
/// with a plain average is 13.7 points off, nearly always too high.
pub fn move_accuracy(wp_loss: f64) -> f64 {
    (245.0 * (-0.03 * wp_loss).exp() - 145.0).clamp(0.0, 100.0)
}

/// A player's accuracy over a game: a power mean of their moves' accuracies, which weighs
/// the mistakes more than a plain average does.
pub fn game_accuracy(moves: &[f64]) -> Option<f64> {
    const POWER: f64 = 0.4;
    if moves.is_empty() {
        return None;
    }
    let sum: f64 = moves.iter().map(|a| a.max(1.0).powf(POWER)).sum();
    Some((sum / moves.len() as f64).powf(1.0 / POWER))
}

pub fn uci_to_move(pos: &Chess, uci: &str) -> Option<Move> {
    UciMove::from_ascii(uci.as_bytes()).ok()?.to_move(pos).ok()
}

/// Why a move is a Miss, as its comment says it (unless it let a forced mate go).
const MISS_WHY: &str = "it doesn\u{2019}t punish the error";

/// The mildest grade for a move that turns a position without a forced mate into being mated,
/// or lets the mover's own forced mate go. The win-chance curve is nearly flat when a side is
/// far ahead, so walking into mate in 1 from -7 would otherwise cost next to nothing.
/// Chess.com's labels split sharply by the mate's length (`brilliant_bench classes`): up to 3
/// moves it is a Mistake (allowed) or a Miss (let go), up to 8 mostly Good.
pub fn mate_slip(before: Score, after: Score, mover: Color) -> Option<Class> {
    let mate = |s: Score| match s {
        Score::Mate { white_wins, moves } => Some((white_wins == (mover == Color::White), moves)),
        Score::Cp(_) => None,
    };
    match (mate(before), mate(after)) {
        (Some((true, _)), Some((true, _))) | (Some((false, _)), _) => None,
        (Some((true, 0..=3)), _) => Some(Class::Miss),
        (_, Some((false, 0..=3))) => Some(Class::Mistake),
        (Some((true, 4..=8)), _) | (_, Some((false, 4..=8))) => Some(Class::Good),
        _ => None,
    }
}

/// `wp_after`: the mover's winning chances after the move, 0-100.
fn comment_for(class: Class, san: &str, best: Option<&str>, wp_after: f64) -> String {
    let alt = |s: &str| match best {
        Some(b) if b != san => format!("{s} Best was {b}."),
        _ => s.to_string(),
    };
    let mate = san.ends_with('#');
    match class {
        Class::Brilliant if mate => format!("{san} is brilliant: checkmate!"),
        Class::Brilliant => format!("{san} is brilliant!"),
        Class::Great if mate => format!("{san} is a great move: checkmate."),
        _ if mate && !class.shows_hint() => format!("{san} is checkmate."),
        Class::Great if wp_after >= 70.0 => format!("{san} is a great move: it keeps the win."),
        Class::Great => format!("{san} is a great move: it holds the position."),
        Class::Best => format!("{san} is the best move."),
        Class::Excellent => alt(&format!("{san} is excellent.")),
        Class::Good => alt(&format!("{san} is good.")),
        Class::Book => format!("{san} is a book move."),
        Class::Forced => format!("{san} was forced."),
        Class::Inaccuracy => alt(&format!("{san} is an inaccuracy.")),
        Class::Mistake => alt(&format!("{san} is a mistake.")),
        Class::Miss => alt(&format!("{san} is a miss: {MISS_WHY}.")),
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
/// only feeds the grades of the move into it, the move out of it and (for a
/// Great move) the move after that, so if all are graded without the engine,
/// a rough eval will do.
pub fn needs_deep_eval(game: &Game) -> Vec<bool> {
    let free = engine_free_classes(game);
    let graded = |i: usize| free[i].is_none();
    let n = free.len();
    (0..=n)
        .map(|i| (i > 0 && graded(i - 1)) || (i < n && graded(i)) || (i + 1 < n && graded(i + 1)))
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

        let class = if let Some(c) = free[i] {
            c
        } else {
            let [ex, good, inacc, mist] = LOSS_THRESHOLDS.map(f64::from);
            // Chess.com's deeper engine often prefers a move ours scores a hair lower.
            let mut c = if is_best || plain_loss < BEST_SLACK {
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

            // (Classes are ordered mildest first from Best to Blunder.)
            if !is_best {
                c = match mate_slip(eb.score, ea.score, color) {
                    Some(Class::Miss) => Class::Miss,
                    Some(floor) => c.max(floor),
                    None => c,
                };
            }

            // Miss: the opponent's error (a Miss is one too) gave you a chance and you let it
            // go. Falling into a clearly lost position instead stays a Mistake/Blunder.
            if matches!(c, Class::Mistake | Class::Blunder)
                && matches!(
                    prev_class,
                    Some(Class::Mistake | Class::Blunder | Class::Miss)
                )
                && wp_before >= MISS_MIN_BEFORE
                && wp_after >= 20.0
            {
                c = Class::Miss;
            }

            let brilliant = crate::brilliant::features(&game.positions, i, &pm.mv, &pm.uci, eb, ea)
                .is_some_and(|f| f.probability() >= crate::brilliant::THRESHOLD);
            if brilliant {
                c = Class::Brilliant;
            } else if is_best && eb.second.is_some() {
                let great = crate::great::Features {
                    best: wp_before,
                    second: eb.second.map(|s| {
                        (
                            s.expected_pct_for(color, elo),
                            s.expected_pct_for(color, None),
                        )
                    }),
                    best_plain: eb.score.expected_pct_for(color, None),
                    prev: (i > 0)
                        .then(|| evals[i - 1].as_ref())
                        .flatten()
                        .map(|e| e.score.expected_pct_for(color, elo)),
                    recapture: i > 0
                        && game.moves[i - 1].mv.is_capture()
                        && pm.mv.is_capture()
                        && game.moves[i - 1].mv.to() == pm.mv.to(),
                    in_check: before.is_check(),
                    capture: pm.mv.is_capture(),
                    gives_check: game.positions[i + 1].is_check(),
                    legal_moves: before.legal_moves().len(),
                    lead: crate::brilliant::material(before, color)
                        - crate::brilliant::material(before, !color),
                    prev_error: matches!(
                        prev_class,
                        Some(Class::Mistake | Class::Blunder | Class::Miss)
                    ),
                };
                if great.probability() >= crate::great::THRESHOLD {
                    c = Class::Great;
                }
            }
            c
        };

        // The engine's own choice loses nothing: a drop is only the two searches disagreeing.
        let accuracy = if matches!(
            class,
            Class::Book | Class::Forced | Class::Best | Class::Great | Class::Brilliant
        ) {
            100.0
        } else {
            move_accuracy(plain_loss)
        };
        // Written like the played move, with "+" or "#", only where the comment names it.
        let best_san = best_move
            .filter(|_| class.shows_hint())
            .map(|m| SanPlus::from_move_and_play_unchecked(&mut before.clone(), m).to_string());
        let mut comment = comment_for(class, &pm.san, best_san.as_deref(), wp_after);
        if class == Class::Miss && mate_slip(eb.score, ea.score, color) == Some(Class::Miss) {
            comment = comment.replace(MISS_WHY, "it lets a forced mate go");
        }
        moves.push(Some(MoveReview {
            ply: i + 1,
            color,
            san: pm.san.clone(),
            class,
            accuracy,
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

#[cfg(test)]
mod tests {
    #[test]
    fn mating_and_great_comments() {
        assert_eq!(
            comment_for(Class::Great, "Rd8#", None, 100.0),
            "Rd8# is a great move: checkmate."
        );
        assert_eq!(
            comment_for(Class::Best, "Qh7#", None, 100.0),
            "Qh7# is checkmate."
        );
        assert_eq!(
            comment_for(Class::Brilliant, "Qxh7#", None, 100.0),
            "Qxh7# is brilliant: checkmate!"
        );
        assert_eq!(
            comment_for(Class::Great, "Nf5", None, 85.0),
            "Nf5 is a great move: it keeps the win."
        );
        assert_eq!(
            comment_for(Class::Great, "Kg1", None, 48.0),
            "Kg1 is a great move: it holds the position."
        );
        assert_eq!(
            comment_for(Class::Mistake, "Qh5", Some("Qh4#"), 30.0),
            "Qh5 is a mistake. Best was Qh4#."
        );
    }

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
                second: Some(Score::Cp(-1000)),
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
        // Lets the win go and ends up clearly lost: still a blunder.
        assert_eq!(run(-500), Class::Blunder);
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
        assert!(!d[0] && !d[5]);
        // Position 6 feeds the Great check of the graded move out of position 7.
        assert!(d[6] && d[7] && d[8]);
    }

    #[test]
    fn rough_evals_never_reach_a_grade() {
        // Whatever a position that isn't searched deeply says, no grade or accuracy moves.
        for pgn in [
            "1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Bxc6 Qh4",
            "1. e4 e5 2. Qh5 Ke7 3. Qxe5#",
            "[FEN \"k7/8/8/8/8/8/1r6/K7 w - - 0 1\"]\n\n1. Kxb2 Kb7 2. Kb3 Kb6",
        ] {
            let g = parse(pgn).unwrap();
            let deep = needs_deep_eval(&g);
            let run = |rough: i32| {
                let evals: Vec<_> = (0..g.positions.len())
                    .map(|i| ev(if deep[i] { 40 * i as i32 } else { rough }, "a1a1"))
                    .collect();
                let r = review(&g, &evals);
                let m: Vec<_> = r
                    .moves
                    .iter()
                    .flatten()
                    .map(|m| (m.class, m.accuracy))
                    .collect();
                (m, r.white.accuracy, r.black.accuracy)
            };
            assert_eq!(run(-900), run(900));
        }
    }

    #[test]
    fn accuracy_curve() {
        assert!(move_accuracy(0.0) > 99.9);
        assert!(move_accuracy(100.0) == 0.0);
        assert!(move_accuracy(5.0) > 60.0 && move_accuracy(5.0) < 70.0);
        // Mistakes weigh more than in a plain average, and a clean game is 100.
        assert!((game_accuracy(&[100.0, 100.0]).unwrap() - 100.0).abs() < 1e-9);
        let g = game_accuracy(&[100.0, 0.0]).unwrap();
        assert!(g > 20.0 && g < 40.0, "{g}");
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
    fn missed_mate_names_it() {
        let g = parse(
            "[FEN \"rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2\"]\n\n2... d6 *",
        )
        .unwrap();
        let evals = vec![
            Some(PosEval {
                score: Score::Mate {
                    white_wins: false,
                    moves: 1,
                },
                best: Some("d8h4".into()),
                second: None,
            }),
            ev(0, "e2e4"),
        ];
        let m = review(&g, &evals).moves[0].clone().unwrap();
        assert_eq!(m.class, Class::Miss);
        assert_eq!(
            m.comment,
            "d6 is a miss: it lets a forced mate go. Best was Qh4#."
        );
    }

    #[test]
    fn mates_in_lopsided_positions() {
        let mate = |white_wins, moves| Score::Mate { white_wins, moves };
        let (w, b) = (Color::White, Color::Black);
        // Allowing a quick mate is a mistake however lost the position was.
        assert_eq!(
            mate_slip(Score::Cp(-900), mate(false, 1), w),
            Some(Class::Mistake)
        );
        assert_eq!(
            mate_slip(Score::Cp(900), mate(true, 3), b),
            Some(Class::Mistake)
        );
        assert_eq!(
            mate_slip(Score::Cp(-900), mate(false, 6), w),
            Some(Class::Good)
        );
        assert_eq!(mate_slip(Score::Cp(-900), mate(false, 12), w), None);
        // Letting your own go.
        assert_eq!(
            mate_slip(mate(true, 2), Score::Cp(900), w),
            Some(Class::Miss)
        );
        assert_eq!(
            mate_slip(mate(false, 5), Score::Cp(-900), b),
            Some(Class::Good)
        );
        // Still mating, or mated either way.
        assert_eq!(mate_slip(mate(true, 1), mate(true, 4), w), None);
        assert_eq!(mate_slip(mate(false, 5), mate(false, 1), w), None);
        assert_eq!(mate_slip(mate(true, 1), mate(true, 0), w), None);

        // In a review: Black, lost at +9, walks into mate in 1.
        let g = parse("[FEN \"4k3/8/8/8/8/8/4P3/4K3 w - - 0 1\"]\n\n1. e4 Kd7 2. Kd2 *").unwrap();
        let evals = vec![
            ev(900, "e2e4"),
            ev(900, "e8f7"),
            Some(PosEval {
                score: mate(true, 1),
                best: Some("e1f2".into()),
                second: None,
            }),
            ev(900, "d7e6"),
        ];
        let c: Vec<_> = review(&g, &evals)
            .moves
            .into_iter()
            .map(|m| m.unwrap().class)
            .collect();
        assert_eq!(c, [Class::Best, Class::Mistake, Class::Miss]);
    }

    #[test]
    fn miss_after_a_miss() {
        // Both sides in turn let a chance go: the second one is a miss too.
        let g =
            parse("[FEN \"4k3/8/8/8/8/8/4P3/4K3 w - - 0 1\"]\n\n1. e4 Kd7 2. Kd2 Kd6 *").unwrap();
        let evals = vec![
            ev(0, "e2e4"),
            ev(0, "e8f7"),
            ev(600, "e1f2"),
            ev(-150, "d7e6"),
            ev(100, "d2d3"),
        ];
        let c: Vec<_> = review(&g, &evals)
            .moves
            .into_iter()
            .map(|m| m.unwrap().class)
            .collect();
        assert_eq!(c, [Class::Best, Class::Blunder, Class::Miss, Class::Miss]);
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
    fn claimable_draws_at_the_end() {
        let g = parse("1. Nf3 Nf6 2. Ng1 Ng8 3. Nf3 Nf6 4. Ng1 Ng8").unwrap();
        assert_eq!(game_eval(&g, 8).unwrap().score, Score::Cp(0));
        // Twice is not enough, and only the final position counts.
        assert!(game_eval(&g, 4).is_none());
        let g = parse("1. Nf3 Nf6 2. Ng1 Ng8 3. Nf3 Nf6 4. Ng1").unwrap();
        assert!(game_eval(&g, 7).is_none());
        // A game won some other way keeps the engine's eval.
        let g = parse("1. Nf3 Nf6 2. Ng1 Ng8 3. Nf3 Nf6 4. Ng1 Ng8 1-0").unwrap();
        assert!(game_eval(&g, 8).is_none());
        let g = parse("[Result \"0-1\"]\n\n1. Nf3 Nf6 2. Ng1 Ng8 3. Nf3 Nf6 4. Ng1 Ng8").unwrap();
        assert!(game_eval(&g, 8).is_none());
        // 50-move rule.
        let g = parse("[FEN \"8/8/8/4k3/8/8/3QK3/8 w - - 99 80\"]\n\n80. Qd3").unwrap();
        assert_eq!(game_eval(&g, 1).unwrap().score, Score::Cp(0));
        // Mate still wins.
        let g = parse("1. f3 e5 2. g4 Qh4#").unwrap();
        assert!(matches!(
            game_eval(&g, 4).unwrap().score,
            Score::Mate { .. }
        ));
    }
}
